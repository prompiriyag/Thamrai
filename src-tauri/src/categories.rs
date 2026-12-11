//! Fixed categories and the default program-to-category mapping.

pub const CATEGORIES: [&str; 6] = ["Work", "Study", "Entertainment", "Social", "Browser", "Other"];

/// Default category for a program. `app` is the stored executable name.
/// The mapping is only used when an app is first seen; it never overwrites a stored category.
pub fn default_category(app: &str) -> &'static str {
    let lower = app.to_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    match stem {
        // Work
        "code" | "code - insiders" | "devenv" | "winword" | "excel" | "powerpnt" | "onenote" | "outlook"
        | "windowsterminal" | "wt" | "cmd" | "powershell" | "pwsh" | "idea64" | "pycharm64" | "rustrover64"
        | "clion64" | "webstorm64" | "sublime_text" | "notepad++" | "gnome-terminal"
        | "konsole" | "xterm" | "alacritty" | "kitty" | "libreoffice" | "soffice.bin" | "soffice" => "Work",
        // Study
        "anki" | "zotero" | "acrobat" | "acrord32" | "sumatrapdf" | "okular" | "evince" => "Study",
        // Entertainment
        "steam" | "steamwebhelper" | "spotify" | "vlc" | "netflix" | "epicgameslauncher" | "mpv" | "totem"
        | "rhythmbox" => "Entertainment",
        // Social
        "discord" | "line" | "telegram" | "whatsapp" | "slack" | "teams" | "ms-teams" | "signal"
        | "telegram-desktop" | "zoom" => "Social",
        // Browser
        "chrome" | "msedge" | "firefox" | "brave" | "opera" | "vivaldi" | "google-chrome" | "chromium"
        | "chromium-browser" | "microsoft-edge" | "brave-browser" | "librewolf" | "zen" => "Browser",
        _ => "Other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_known_programs() {
        assert_eq!(default_category("code.exe"), "Work");
        assert_eq!(default_category("Chrome.exe"), "Browser");
        assert_eq!(default_category("discord.exe"), "Social");
        assert_eq!(default_category("spotify.exe"), "Entertainment");
        assert_eq!(default_category("firefox"), "Browser");
    }

    #[test]
    fn unknown_goes_to_other() {
        assert_eq!(default_category("mystery.exe"), "Other");
    }

    #[test]
    fn every_default_is_a_fixed_category() {
        for app in ["code.exe", "anki.exe", "steam.exe", "line.exe", "brave.exe", "x.exe"] {
            assert!(CATEGORIES.contains(&default_category(app)));
        }
    }
}
