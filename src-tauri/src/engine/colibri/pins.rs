//! Épingles du pack Colibrì, lues à la compilation dans
//! `packaging/colibri.env` : version, adresse de la Release de l'auteur, et
//! pour chaque système les deux archives (nom, taille, SHA-256).

use std::collections::HashMap;
use std::sync::OnceLock;

use super::Platform;
use super::archive::Kind;

const COLIBRI_ENV: &str = include_str!("../../../../packaging/colibri.env");

/// Archive de la Release : nom du fichier sous [`Pins::url`], taille,
/// SHA-256 (hexadécimal en minuscules).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Archive {
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

/// Épingles pour un système.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pins {
    /// Version de Colibrì (`2.5.0`) : nom du dossier installé.
    pub version: String,
    /// Dossier des fichiers de la Release (avec `/` final).
    pub url: String,
    /// Page du projet, montrée avant l'installation.
    pub homepage: String,
    /// Lot « terminal » : Python fourni et `app/coli`.
    pub terminal: Archive,
    /// Moteur Vulkan (toutes les familles).
    pub engine: Archive,
}

impl Pins {
    /// Les deux archives, dans l'ordre du téléchargement.
    pub fn archives(&self) -> [&Archive; 2] {
        [&self.terminal, &self.engine]
    }

    /// Octets à télécharger.
    pub fn download_bytes(&self) -> u64 {
        self.terminal.size.saturating_add(self.engine.size)
    }
}

/// Épingles de ce système (`None` hors Linux et Windows x86-64).
pub fn current() -> Option<&'static Pins> {
    static PINS: OnceLock<Option<Pins>> = OnceLock::new();
    PINS.get_or_init(|| Platform::current().and_then(|platform| parse(COLIBRI_ENV, platform).ok()))
        .as_ref()
}

fn variables(text: &str) -> HashMap<&str, &str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect()
}

/// Version sûre comme nom de dossier : chiffres, lettres, `.`, `-`, `_`,
/// `+`, sans commencer par un point, sans finir par `.part`, et pas un nom
/// que le dossier du pack emploie déjà (`downloads`, `disabled`).
pub fn valid_version(version: &str) -> bool {
    !version.is_empty()
        && !matches!(version, "downloads" | "disabled")
        && version.len() <= 64
        && !version.starts_with('.')
        && !version.ends_with(".part")
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+'))
}

/// Épingles de `platform` d'après le texte de `colibri.env`.
pub fn parse(env: &str, platform: Platform) -> Result<Pins, String> {
    let vars = variables(env);
    let get = |key: &str| -> Result<String, String> {
        vars.get(key)
            .filter(|value| !value.is_empty())
            .map(|value| (*value).to_owned())
            // i18n-ignore : épingles de la construction.
            .ok_or_else(|| format!("{key} missing"))
    };
    let system = match platform {
        Platform::Linux => "LINUX",
        Platform::Windows => "WINDOWS",
    };
    let archive = |lot: &str| -> Result<Archive, String> {
        let prefix = format!("COLIBRI_{lot}_{system}");
        let file = get(&format!("{prefix}_FILE"))?;
        // Un nom de fichier seul, d'un format que l'app sait extraire.
        if file.contains(['/', '\\', ':'])
            || file.starts_with('.')
            || !matches!(Kind::of(&file), Some(Kind::TarGz | Kind::Zip))
        {
            // i18n-ignore : épingles de la construction.
            return Err(format!("{prefix}_FILE is not an archive name"));
        }
        let sha256 = get(&format!("{prefix}_SHA256"))?;
        if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            // i18n-ignore : épingles de la construction.
            return Err(format!("{prefix}_SHA256 is not a SHA-256"));
        }
        let size: u64 = get(&format!("{prefix}_SIZE"))?
            .parse()
            // i18n-ignore : épingles de la construction.
            .map_err(|_| format!("{prefix}_SIZE is not a number"))?;
        if size == 0 {
            // i18n-ignore : épingles de la construction.
            return Err(format!("{prefix}_SIZE is zero"));
        }
        Ok(Archive {
            file,
            size,
            sha256: sha256.to_ascii_lowercase(),
        })
    };
    let version = get("COLIBRI_VERSION")?;
    if !valid_version(&version) {
        // i18n-ignore : épingles de la construction.
        return Err(format!("COLIBRI_VERSION {version}"));
    }
    let mut url = get("COLIBRI_URL")?;
    if !url.starts_with("https://") {
        // i18n-ignore : épingles de la construction.
        return Err("COLIBRI_URL is not https".to_owned());
    }
    if !url.ends_with('/') {
        url.push('/');
    }
    let homepage = get("COLIBRI_HOMEPAGE")?;
    if !homepage.starts_with("https://") {
        // i18n-ignore : épingles de la construction.
        return Err("COLIBRI_HOMEPAGE is not https".to_owned());
    }
    let (terminal, engine) = (archive("TERMINAL")?, archive("ENGINE")?);
    if terminal.file == engine.file {
        // i18n-ignore : épingles de la construction.
        return Err("the two archives have the same name".to_owned());
    }
    Ok(Pins {
        version,
        url,
        homepage,
        terminal,
        engine,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pinned_file_is_read_for_both_systems() {
        for (platform, extension, system) in [
            (Platform::Linux, ".tar.gz", "linux-x86_64"),
            (Platform::Windows, ".zip", "windows-x86_64"),
        ] {
            let pins = parse(COLIBRI_ENV, platform).unwrap();
            assert_eq!(pins.version, "2.5.0");
            // Fichiers de la Release de l'auteur, à la version épinglée.
            assert_eq!(
                pins.url,
                format!(
                    "https://github.com/JustVugg/colibri/releases/download/v{}/",
                    pins.version
                )
            );
            assert_eq!(pins.homepage, "https://github.com/JustVugg/colibri");
            for archive in pins.archives() {
                assert!(archive.file.ends_with(extension), "{}", archive.file);
                assert!(archive.file.contains(system), "{}", archive.file);
                assert!(
                    archive.file.contains(&format!("-{}-", pins.version)),
                    "{}",
                    archive.file
                );
                assert!(archive.size > 1024 * 1024);
                assert_eq!(archive.sha256.len(), 64);
                assert_eq!(archive.sha256, archive.sha256.to_ascii_lowercase());
            }
            assert!(pins.terminal.file.starts_with("colibri-terminal-"));
            assert!(pins.engine.file.starts_with("colibri-engine-"));
            assert!(pins.engine.file.contains("-vulkan."));
            assert_eq!(pins.download_bytes(), pins.terminal.size + pins.engine.size);
        }
        // Les deux systèmes n'ont pas les mêmes fichiers.
        let linux = parse(COLIBRI_ENV, Platform::Linux).unwrap();
        let windows = parse(COLIBRI_ENV, Platform::Windows).unwrap();
        assert_ne!(linux.terminal.sha256, windows.terminal.sha256);
        assert_ne!(linux.engine.sha256, windows.engine.sha256);
        assert_eq!(linux.download_bytes(), 99_142_724 + 20_160_066);
    }

    #[test]
    fn a_broken_pin_is_refused() {
        let broken = |from: &str, to: &str, platform| {
            assert!(COLIBRI_ENV.contains(from), "{from}");
            parse(&COLIBRI_ENV.replace(from, to), platform)
        };
        // Empreinte illisible : ce système seulement.
        assert!(
            broken(
                "COLIBRI_ENGINE_LINUX_SHA256=",
                "COLIBRI_ENGINE_LINUX_SHA256=zz",
                Platform::Linux
            )
            .is_err()
        );
        assert!(
            broken(
                "COLIBRI_ENGINE_LINUX_SHA256=",
                "COLIBRI_ENGINE_LINUX_SHA256=zz",
                Platform::Windows
            )
            .is_ok()
        );
        // Nom qui sort du dossier, format inconnu, taille nulle ou absente.
        assert!(
            broken(
                "COLIBRI_TERMINAL_WINDOWS_FILE=",
                "COLIBRI_TERMINAL_WINDOWS_FILE=../",
                Platform::Windows
            )
            .is_err()
        );
        assert!(
            broken(
                "linux-x86_64-vulkan.tar.gz",
                "linux-x86_64-vulkan.tar.xz",
                Platform::Linux
            )
            .is_err()
        );
        assert!(
            broken(
                "COLIBRI_TERMINAL_LINUX_SIZE=99142724",
                "COLIBRI_TERMINAL_LINUX_SIZE=0",
                Platform::Linux
            )
            .is_err()
        );
        assert!(
            broken(
                "COLIBRI_TERMINAL_LINUX_SIZE=",
                "COLIBRI_OTHER=",
                Platform::Linux
            )
            .is_err()
        );
        // Adresse en clair, version qui ne peut pas nommer un dossier.
        assert!(
            broken(
                "COLIBRI_URL=https://",
                "COLIBRI_URL=http://",
                Platform::Linux
            )
            .is_err()
        );
        assert!(
            broken(
                "COLIBRI_VERSION=2.5.0",
                "COLIBRI_VERSION=../2.5.0",
                Platform::Linux
            )
            .is_err()
        );
    }

    #[test]
    fn a_version_names_a_folder() {
        for good in ["2.5.0", "2.5.0-rc1", "10.0.1+build_2"] {
            assert!(valid_version(good), "{good}");
        }
        for bad in [
            "",
            ".",
            "..",
            ".hidden",
            "a/b",
            "a\\b",
            "2.5.0.part",
            "a b",
            "downloads",
            "disabled",
        ] {
            assert!(!valid_version(bad), "{bad}");
        }
    }
}
