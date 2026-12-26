//! Saved plug-in settings: where they are on each system, and the files ("id value" per line).

use std::path::PathBuf;

fn env(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The user's home folder.
pub fn home() -> Option<PathBuf> {
    env("HOME").or_else(|| if cfg!(windows) { env("USERPROFILE") } else { None })
}

/// The folder all plug-ins' settings are in, given how a system is set up: `~/.config` on Linux,
/// `%APPDATA%` on Windows, `~/Library/Application Support` on a Mac (unless settings were
/// already saved in `~/.config` there, where Studio kept them at first).
fn root_in(os: &str, xdg: Option<PathBuf>, appdata: Option<PathBuf>, home: Option<PathBuf>, exists: impl Fn(&std::path::Path) -> bool) -> Option<PathBuf> {
    let under = |base: PathBuf| base.join("bramble-studio").join("plug-in-settings");
    if let Some(x) = xdg {
        return Some(under(x));
    }
    match os {
        "windows" => appdata.or_else(|| home.map(|h| h.join("AppData").join("Roaming"))).map(under),
        "macos" => {
            let h = home?;
            let (new, old) = (under(h.join("Library").join("Application Support")), under(h.join(".config")));
            Some(if !exists(&new) && exists(&old) { old } else { new })
        }
        _ => home.map(|h| under(h.join(".config"))),
    }
}

/// The folder all plug-ins' settings are in.
pub fn settings_root() -> Option<PathBuf> {
    root_in(std::env::consts::OS, env("XDG_CONFIG_HOME"), env("APPDATA"), home(), |p| p.is_dir())
}

pub fn settings_dir(plugin: &str) -> Option<PathBuf> {
    // (Quick Sampler's settings: Logic's default folder, ~/Music/Audio Music Apps/Plug-In
    // Settings/Quick Sampler)
    if plugin == "Quick Sampler" {
        return home().map(|h| h.join("Music/Audio Music Apps/Plug-In Settings/Quick Sampler"));
    }
    Some(settings_root()?.join(plugin.replace('/', "-")))
}

/// The setting Save Setting As Default writes (loaded whenever the plug-in is inserted).
pub const USER_DEFAULT: &str = "#user-default";

/// The plug-in's user default setting file, when one was saved.
pub fn user_default(plugin: &str) -> Option<PathBuf> {
    settings_dir(plugin).map(|d| d.join(format!("{USER_DEFAULT}.txt"))).filter(|p| p.exists())
}

/// The settings saved for a plug-in (name, path), by name; a setting in a folder inside the
/// plug-in's folder is named "Folder/Name".
pub fn saved_settings(plugin: &str) -> Vec<(String, PathBuf)> {
    let Some(dir) = settings_dir(plugin) else { return Vec::new() };
    let mut v: Vec<(String, PathBuf)> = Vec::new();
    let is_setting = |p: &std::path::Path| p.extension().is_some_and(|x| x == "txt") && !p.file_stem().is_some_and(|n| n.to_string_lossy().starts_with('#'));
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            let folder = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            for f in std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()).filter(|f| is_setting(f)) {
                v.push((format!("{folder}/{}", f.file_stem().unwrap_or_default().to_string_lossy()), f));
            }
        } else if is_setting(&p) {
            v.push((p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), p));
        }
    }
    v.sort();
    v
}

/// A setting's file: "Name" in the plug-in's folder, "Folder/Name" in a folder inside it.
pub fn setting_file(dir: &std::path::Path, name: &str) -> PathBuf {
    let clean = |s: &str| s.trim().replace(['\\', ':'], "-").trim_start_matches('.').to_string();
    match name.split_once('/') {
        Some((folder, n)) if !clean(folder).is_empty() && !clean(n).is_empty() => dir.join(clean(folder)).join(format!("{}.txt", clean(&n.replace('/', "-")))),
        _ => dir.join(format!("{}.txt", clean(&name.replace('/', "-")))),
    }
}

/// A saved setting: "id value" per line.
pub fn read_setting(path: &std::path::Path) -> Option<Vec<(u32, f32)>> {
    let t = std::fs::read_to_string(path).ok()?;
    Some(t.lines().filter_map(|l| {
        let mut w = l.split_whitespace();
        Some((w.next()?.parse().ok()?, w.next()?.parse().ok()?))
    }).collect())
}

pub fn write_setting(plugin: &str, name: &str, params: &[lg_dsp::Param], values: &[f32]) -> Option<()> {
    let dir = settings_dir(plugin)?;
    let file = setting_file(&dir, name);
    std::fs::create_dir_all(file.parent()?).ok()?;
    let body: String = params.iter().zip(values).map(|(p, v)| format!("{} {}\n", p.id, v)).collect();
    std::fs::write(file, body).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_system_keeps_settings_where_it_should() {
        let h = || Some(PathBuf::from("/h"));
        let end = "bramble-studio/plug-in-settings";
        let none = |_: &std::path::Path| false;
        assert_eq!(root_in("linux", None, None, h(), none), Some(PathBuf::from("/h/.config").join(end)));
        assert_eq!(root_in("linux", Some("/x".into()), None, h(), none), Some(PathBuf::from("/x").join(end)));
        assert_eq!(root_in("windows", None, Some("/roam".into()), h(), none), Some(PathBuf::from("/roam").join(end)));
        assert_eq!(root_in("windows", None, None, h(), none), Some(PathBuf::from("/h/AppData/Roaming").join(end)));
        let new = PathBuf::from("/h/Library/Application Support").join(end);
        let old = PathBuf::from("/h/.config").join(end);
        assert_eq!(root_in("macos", None, None, h(), none), Some(new.clone()));
        assert_eq!(root_in("macos", None, None, h(), |p| p == old), Some(old.clone()), "presets saved before stay where they are");
        assert_eq!(root_in("macos", None, None, h(), |_| true), Some(new));
        assert_eq!(root_in("linux", None, None, None, none), None);
    }
}
