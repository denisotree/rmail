//! What KDE Plasma's own configuration says about the desktop. The settings
//! portal does not tell it: Plasma's panel has a theme apart from the colour
//! scheme, and the title-bar buttons the portal gives there are GNOME's.

use std::path::{Path, PathBuf};

/// The directories KDE looks in, most important first.
pub(crate) struct Dirs {
    /// `$XDG_CONFIG_HOME`, then `$XDG_CONFIG_DIRS`. Plasma puts the defaults
    /// of the global theme, `~/.config/kdedefaults`, first among the latter.
    pub(crate) config: Vec<PathBuf>,
    /// `$XDG_DATA_HOME`, then `$XDG_DATA_DIRS`.
    #[cfg(any(test, not(feature = "flatpak")))]
    pub(crate) data: Vec<PathBuf>,
}

impl Dirs {
    #[cfg(linux_desktop)]
    pub(crate) fn from_env() -> Self {
        let directories = |user: &str, fallback: &str, system: &str, defaults: &str| {
            let user = std::env::var_os(user)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(fallback)));
            let system = std::env::var_os(system)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| defaults.into());
            user.into_iter()
                .chain(std::env::split_paths(&system))
                .filter(|path| path.is_absolute())
                .collect()
        };
        Self {
            config: directories("XDG_CONFIG_HOME", ".config", "XDG_CONFIG_DIRS", "/etc/xdg"),
            #[cfg(any(test, not(feature = "flatpak")))]
            data: directories(
                "XDG_DATA_HOME",
                ".local/share",
                "XDG_DATA_DIRS",
                "/usr/local/share:/usr/share",
            ),
        }
    }

    /// The configuration file `name` of every directory in one text, the most
    /// important last: of a key given twice, the last value counts.
    pub(crate) fn config(&self, name: &str) -> String {
        self.config
            .iter()
            .rev()
            .filter_map(|directory| std::fs::read_to_string(directory.join(name)).ok())
            .flat_map(|contents| [contents, "\n".to_owned()])
            .collect()
    }

    /// The panel's background, when Plasma's theme has colours of its own.
    /// Without them, as in the default theme, the panel follows the colour
    /// scheme.
    #[cfg(any(test, not(feature = "flatpak")))]
    pub(crate) fn panel_colour(&self) -> Option<[u8; 3]> {
        let config = self.config("plasmarc");
        let theme = last_value(&config, "Theme", "name")?;
        // The name is one directory's, never a path out of the themes.
        if theme.is_empty() || theme == ".." || theme.contains('/') {
            return None;
        }
        let colours = Path::new("plasma/desktoptheme").join(theme).join("colors");
        let colours = self
            .data
            .iter()
            .find_map(|directory| std::fs::read_to_string(directory.join(&colours)).ok())?;
        let mut channels = last_value(&colours, "Colors:Window", "BackgroundNormal")?
            .split(',')
            .map(|channel| channel.trim().parse().ok());
        Some([channels.next()??, channels.next()??, channels.next()??])
    }
}

#[cfg(any(test, not(feature = "flatpak")))]
fn last_value<'a>(contents: &'a str, group: &str, key: &str) -> Option<&'a str> {
    ini_group(contents, group)
        .filter(|(name, _)| *name == key)
        .last()
        .map(|(_, value)| value)
}

/// Entries of one group in a freedesktop/GLib key file.
pub(crate) fn ini_group<'a>(
    contents: &'a str,
    group: &str,
) -> impl Iterator<Item = (&'a str, &'a str)> {
    let mut in_group = false;
    contents.lines().filter_map(move |line| {
        let line = line.trim();
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            in_group = name == group;
            return None;
        }
        if !in_group || line.starts_with('#') || line.starts_with(';') {
            return None;
        }
        let (key, value) = line.split_once('=')?;
        Some((key.trim(), value.trim()))
    })
}

#[cfg(test)]
mod tests {
    use super::Dirs;
    use std::path::Path;

    fn write(path: &Path, contents: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    fn dirs(root: &Path) -> Dirs {
        Dirs {
            config: ["user", "user/kdedefaults", "system"]
                .map(|name| root.join(name))
                .to_vec(),
            data: ["home-data", "data"].map(|name| root.join(name)).to_vec(),
        }
    }

    #[test]
    fn the_panels_colour_comes_from_the_theme_in_use() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let dirs = dirs(root);
        assert_eq!(dirs.panel_colour(), None, "nothing is configured");

        // As Fedora ships it: a dark panel under a light colour scheme.
        let themes = root.join("data/plasma/desktoptheme");
        write(
            &themes.join("breeze-dark/colors"),
            "[Colors:Button]\nBackgroundNormal=1,2,3\n\n[Colors:Window]\nBackgroundNormal=32,35,38\n",
        );
        write(
            &themes.join("breeze-light/colors"),
            "[Colors:Window]\nBackgroundNormal=239, 240, 241\n",
        );
        write(&themes.join("default/metadata.json"), "{}");
        write(
            &root.join("user/kdedefaults/plasmarc"),
            "[Theme]\nname=breeze-dark",
        );
        assert_eq!(dirs.panel_colour(), Some([32, 35, 38]));

        // What the user chose wins over the global theme's default.
        write(&root.join("user/plasmarc"), "[Theme]\nname=breeze-light\n");
        assert_eq!(dirs.panel_colour(), Some([239, 240, 241]));

        // The default theme has no colours, and follows the scheme.
        for name in [
            "default",
            "missing",
            "",
            "..",
            "../desktoptheme/breeze-dark",
        ] {
            write(
                &root.join("user/plasmarc"),
                &format!("[Theme]\nname={name}\n"),
            );
            assert_eq!(dirs.panel_colour(), None, "{name:?}");
        }
    }

    #[test]
    fn a_configuration_file_ends_with_the_most_important_directory() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        write(&root.join("system/kwinrc"), "system");
        write(&root.join("user/kwinrc"), "user");
        assert_eq!(dirs(root).config("kwinrc"), "system\nuser\n");
        assert_eq!(dirs(root).config("plasmarc"), "");
    }
}
