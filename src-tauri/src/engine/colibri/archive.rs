//! Extraction des archives du pack Colibrì (.tar.gz sous Linux, .zip sous
//! Windows) : l'arborescence est gardée (modèle : `tools/install.rs`), le
//! droit d'exécution repris de l'archive, et tout ce qui pourrait écrire ou
//! mener hors du dossier d'arrivée fait échouer l'extraction entière.
//!
//! Refusés : chemin absolu, de lecteur, `..`, nom interdit par Windows
//! ([`safe_relative`], la même règle sur les deux systèmes), lien physique,
//! fichier spécial (périphérique, tube, fichier à trous), entrée chiffrée,
//! doublon, plus de [`MAX_ENTRIES`] entrées ou de [`MAX_TOTAL`] octets
//! (compte des octets vraiment écrits, pas de l'en-tête).
//!
//! Liens symboliques : le lot « terminal » de Linux en contient 1 049, tous
//! relatifs et internes (`python/bin/python3 -> python3.12`, entrées de
//! `terminfo`), dont l'interpréteur lui-même : ils sont donc permis dans un
//! .tar.gz, à trois conditions. La cible est relative et, lue composant par
//! composant depuis le dossier du lien, ne remonte jamais au-dessus du
//! dossier d'arrivée ([`link_stays_inside`]). Les liens ne sont créés
//! qu'APRÈS tous les fichiers et dossiers : aucune écriture ne traverse
//! jamais un lien. Enfin chaque lien créé est résolu par le système
//! (`canonicalize`) et doit mener à un fichier existant sous le dossier
//! d'arrivée (une chaîne de liens qui sortirait est ainsi vue, un lien mort
//! refusé). Dans un .zip, tout lien est refusé (Windows : en créer demande
//! un droit que l'app n'a pas).
//!
//! Logique pure : les deux formats sont essayés sous Linux.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub use crate::engine::cuda::archive::cancelled;
use crate::tools::install::safe_relative;

/// Entrées au plus dans une archive (lot « terminal » de Linux : 7 144).
pub const MAX_ENTRIES: usize = 50_000;
/// Octets extraits au plus par archive (lot « terminal » de Linux : 323 Mo).
pub const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;

/// Format d'une archive, d'après son nom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    TarGz,
    Zip,
}

impl Kind {
    pub fn of(name: &str) -> Option<Kind> {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            Some(Kind::TarGz)
        } else if lower.ends_with(".zip") {
            Some(Kind::Zip)
        } else {
            None
        }
    }
}

/// Bornes et règles d'une extraction.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub max_entries: usize,
    pub max_total: u64,
    /// Deux noms qui ne diffèrent que par la casse sont un doublon (NTFS).
    /// Faux sous Linux : `terminfo` a `2621A` et `2621a`.
    pub fold_case: bool,
}

impl Rules {
    /// Règles de `windows` (vrai : système de fichiers sans casse).
    pub fn of(windows: bool) -> Rules {
        Rules {
            max_entries: MAX_ENTRIES,
            max_total: MAX_TOTAL,
            fold_case: windows,
        }
    }
}

/// Bilan d'une extraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extracted {
    /// Octets écrits.
    pub bytes: u64,
    pub files: usize,
    pub links: usize,
}

fn invalid(detail: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, detail.into())
}

/// La cible `target` d'un lien symbolique rangé à `link` (chemin relatif au
/// dossier d'arrivée) reste dans ce dossier : relative, sans `\`, lecteur ni
/// caractère de contrôle, et sa lecture composant par composant depuis le
/// dossier du lien ne remonte jamais au-dessus de la racine.
pub fn link_stays_inside(link: &Path, target: &str) -> bool {
    if target.is_empty()
        || target.starts_with('/')
        || target
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | ':'))
    {
        return false;
    }
    let mut depth = link.components().count().saturating_sub(1);
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            _ => depth += 1,
        }
    }
    true
}

/// État d'une extraction en cours.
struct Sink<'a> {
    dest: &'a Path,
    rules: Rules,
    cancel: &'a AtomicBool,
    entries: usize,
    seen: HashSet<String>,
    /// Liens à créer à la fin : (chemin relatif, cible).
    links: Vec<(PathBuf, String)>,
    bytes: u64,
    files: usize,
    buffer: Vec<u8>,
}

impl<'a> Sink<'a> {
    fn new(dest: &'a Path, rules: Rules, cancel: &'a AtomicBool) -> Sink<'a> {
        Sink {
            dest,
            rules,
            cancel,
            entries: 0,
            seen: HashSet::new(),
            links: Vec::new(),
            bytes: 0,
            files: 0,
            buffer: vec![0u8; 1 << 20],
        }
    }

    /// Une entrée de plus : annulation et borne du nombre.
    fn entry(&mut self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        self.entries += 1;
        if self.entries > self.rules.max_entries {
            // i18n-ignore : détail technique, dans un message traduit.
            return Err(invalid("too many entries"));
        }
        Ok(())
    }

    /// Chemin relatif sûr de `name` (un `./` initial est admis).
    fn relative(&self, name: &str) -> io::Result<PathBuf> {
        let name = name.strip_prefix("./").unwrap_or(name);
        // i18n-ignore : détail technique, dans un message traduit.
        safe_relative(name).ok_or_else(|| invalid(format!("unsafe path: {name}")))
    }

    /// Fichier ou lien vu une seule fois.
    fn once(&mut self, relative: &Path, name: &str) -> io::Result<()> {
        let mut key = relative.to_string_lossy().into_owned();
        if self.rules.fold_case {
            key = key.to_lowercase();
        }
        if !self.seen.insert(key) {
            // i18n-ignore : détail technique, dans un message traduit.
            return Err(invalid(format!("duplicate entry: {name}")));
        }
        Ok(())
    }

    fn directory(&mut self, name: &str) -> io::Result<()> {
        let relative = self.relative(name)?;
        std::fs::create_dir_all(self.dest.join(relative))
    }

    fn file(&mut self, name: &str, mut from: impl Read, executable: bool) -> io::Result<()> {
        let relative = self.relative(name)?;
        self.once(&relative, name)?;
        let target = self.dest.join(&relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = File::options().write(true).create_new(true).open(&target)?;
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(cancelled());
            }
            let read = match from.read(&mut self.buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(invalid(error.to_string())),
            };
            self.bytes += read as u64;
            if self.bytes > self.rules.max_total {
                // i18n-ignore : détail technique, dans un message traduit.
                return Err(invalid("archive too large once extracted"));
            }
            file.write_all(&self.buffer[..read])?;
        }
        drop(file);
        self.files += 1;
        super::os::set_executable(&target, executable)
    }

    fn link(&mut self, name: &str, target: &str) -> io::Result<()> {
        let relative = self.relative(name)?;
        self.once(&relative, name)?;
        if !link_stays_inside(&relative, target) {
            // i18n-ignore : détail technique, dans un message traduit.
            return Err(invalid(format!("link leaving the folder: {name}")));
        }
        self.links.push((relative, target.to_owned()));
        Ok(())
    }

    /// Crée les liens (tous les fichiers sont écrits), puis les contrôle par
    /// le système : chacun mène à un fichier existant sous `dest`.
    fn finish(self) -> io::Result<Extracted> {
        let links = self.links.len();
        for (relative, target) in &self.links {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(cancelled());
            }
            let path = self.dest.join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            super::os::symlink(target, &path)?;
        }
        if links > 0 {
            let root = std::fs::canonicalize(self.dest)?;
            for (relative, _) in &self.links {
                let inside = std::fs::canonicalize(self.dest.join(relative))
                    .is_ok_and(|resolved| resolved.starts_with(&root));
                if !inside {
                    // i18n-ignore : détail technique, dans un message traduit.
                    return Err(invalid(format!(
                        "link leaving the folder: {}",
                        relative.display()
                    )));
                }
            }
        }
        Ok(Extracted {
            bytes: self.bytes,
            files: self.files,
            links,
        })
    }
}

/// Extrait toute l'archive `archive` dans `dest` (qui existe et est vide) en
/// gardant l'arborescence ; voir l'en-tête du module pour ce qui est refusé.
/// Un échec laisse un dossier partiel : l'appelant l'efface.
pub fn extract_tree(
    archive: &Path,
    kind: Kind,
    dest: &Path,
    rules: Rules,
    cancel: &AtomicBool,
) -> io::Result<Extracted> {
    let file = BufReader::new(File::open(archive)?);
    let mut sink = Sink::new(dest, rules, cancel);
    match kind {
        Kind::TarGz => extract_tar(flate2::read::GzDecoder::new(file), &mut sink)?,
        Kind::Zip => extract_zip(file, &mut sink)?,
    }
    sink.finish()
}

fn extract_tar(reader: impl Read, sink: &mut Sink<'_>) -> io::Result<()> {
    use tar::EntryType;
    let mut tar = tar::Archive::new(reader);
    for entry in tar.entries()? {
        let entry = entry.map_err(|error| invalid(error.to_string()))?;
        sink.entry()?;
        let kind = entry.header().entry_type();
        // En-têtes étendus (pax) : aucun fichier.
        if matches!(kind, EntryType::XGlobalHeader | EntryType::XHeader) {
            continue;
        }
        let name = entry
            .path()
            .map_err(|error| invalid(error.to_string()))?
            .to_str()
            // i18n-ignore : détail technique, dans un message traduit.
            .ok_or_else(|| invalid("path is not UTF-8"))?
            .to_owned();
        match kind {
            EntryType::Directory => sink.directory(&name)?,
            EntryType::Regular | EntryType::Continuous => {
                let executable = entry.header().mode().is_ok_and(|mode| mode & 0o111 != 0);
                sink.file(&name, entry, executable)?;
            }
            EntryType::Symlink => {
                let target = entry
                    .link_name()
                    .map_err(|error| invalid(error.to_string()))?
                    .and_then(|target| target.to_str().map(str::to_owned))
                    // i18n-ignore : détail technique, dans un message traduit.
                    .ok_or_else(|| invalid(format!("unreadable link: {name}")))?;
                sink.link(&name, &target)?;
            }
            // i18n-ignore : détail technique, dans un message traduit.
            EntryType::Link => return Err(invalid(format!("hard link: {name}"))),
            // i18n-ignore : détail technique, dans un message traduit.
            _ => return Err(invalid(format!("special file: {name}"))),
        }
    }
    Ok(())
}

fn extract_zip(file: BufReader<File>, sink: &mut Sink<'_>) -> io::Result<()> {
    /// Type de fichier d'un mode Unix.
    const S_IFMT: u32 = 0o170_000;
    const S_IFREG: u32 = 0o100_000;
    const S_IFDIR: u32 = 0o040_000;
    let zip_error = |error: zip::result::ZipError| invalid(error.to_string());
    let mut zip = zip::ZipArchive::new(file).map_err(zip_error)?;
    if zip.len() > sink.rules.max_entries {
        // i18n-ignore : détail technique, dans un message traduit.
        return Err(invalid("too many entries"));
    }
    for index in 0..zip.len() {
        sink.entry()?;
        let entry = zip.by_index(index).map_err(zip_error)?;
        let name = entry.name().map_err(zip_error)?.into_owned();
        if entry.is_symlink() {
            // i18n-ignore : détail technique, dans un message traduit.
            return Err(invalid(format!("link: {name}")));
        }
        if entry.encrypted() {
            // i18n-ignore : détail technique, dans un message traduit.
            return Err(invalid(format!("encrypted: {name}")));
        }
        let mode = entry.unix_mode();
        if mode.is_some_and(|mode| !matches!(mode & S_IFMT, 0 | S_IFREG | S_IFDIR)) {
            // i18n-ignore : détail technique, dans un message traduit.
            return Err(invalid(format!("special file: {name}")));
        }
        if entry.is_dir() {
            sink.directory(&name)?;
        } else {
            let executable = mode.is_some_and(|mode| mode & 0o111 != 0);
            sink.file(&name, entry, executable)?;
        }
    }
    Ok(())
}

/// Dossier du lot dans `dir` (une archive tout juste extraite) : `dir`
/// lui-même si `marker` y est, sinon son unique sous-dossier s'il le
/// contient (les archives de Linux ont un dossier de tête, celles de
/// Windows n'ont jamais été inspectées : les deux formes sont admises).
pub fn lot_root(dir: &Path, marker: &str) -> io::Result<PathBuf> {
    if dir.join(marker).is_file() {
        return Ok(dir.to_path_buf());
    }
    let mut entries = std::fs::read_dir(dir)?;
    if let (Some(first), None) = (entries.next(), entries.next()) {
        let first = first?;
        if first.file_type()?.is_dir() && first.path().join(marker).is_file() {
            return Ok(first.path());
        }
    }
    // i18n-ignore : détail technique, dans un message traduit.
    Err(invalid(format!("{marker} missing")))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Entrée d'une archive d'essai.
    #[derive(Clone, Debug)]
    pub enum Item<'a> {
        Dir(&'a str),
        /// Chemin, contenu, mode.
        File(&'a str, &'a [u8], u32),
        /// Lien symbolique : chemin, cible.
        Link(&'a str, &'a str),
        /// Lien physique : chemin, cible.
        Hard(&'a str, &'a str),
        /// Tube nommé.
        Fifo(&'a str),
    }

    /// Écrit le nom tel quel dans l'en-tête (`tar::Builder` refuse lui-même
    /// les chemins absolus et `..` : un essai doit pouvoir en produire).
    fn raw_header(name: &str, kind: tar::EntryType, size: u64, mode: u32) -> tar::Header {
        let mut header = tar::Header::new_gnu();
        let bytes = name.as_bytes();
        header.as_old_mut().name[..bytes.len()].copy_from_slice(bytes);
        header.set_entry_type(kind);
        header.set_size(size);
        header.set_mode(mode);
        header
    }

    pub fn tar_gz(items: &[Item<'_>]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for item in items {
            match item {
                Item::Dir(name) => {
                    let mut header = raw_header(name, tar::EntryType::Directory, 0, 0o755);
                    header.set_cksum();
                    builder.append(&header, io::empty()).unwrap();
                }
                Item::File(name, content, mode) => {
                    let mut header =
                        raw_header(name, tar::EntryType::Regular, content.len() as u64, *mode);
                    header.set_cksum();
                    builder.append(&header, *content).unwrap();
                }
                Item::Link(name, target) | Item::Hard(name, target) => {
                    let kind = if matches!(item, Item::Link(..)) {
                        tar::EntryType::Symlink
                    } else {
                        tar::EntryType::Link
                    };
                    let mut header = raw_header(name, kind, 0, 0o777);
                    let bytes = target.as_bytes();
                    header.as_old_mut().linkname[..bytes.len()].copy_from_slice(bytes);
                    header.set_cksum();
                    builder.append(&header, io::empty()).unwrap();
                }
                Item::Fifo(name) => {
                    let mut header = raw_header(name, tar::EntryType::Fifo, 0, 0o644);
                    header.set_cksum();
                    builder.append(&header, io::empty()).unwrap();
                }
            }
        }
        let tar = builder.into_inner().unwrap();
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(&tar).unwrap();
        encoder.finish().unwrap()
    }

    /// Archive zip : `Link` y devient une entrée de lien symbolique ; `Hard`
    /// et `Fifo` n'y existent pas (ignorés).
    pub fn zip(items: &[Item<'_>]) -> Vec<u8> {
        use zip::write::SimpleFileOptions;
        let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for item in items {
            match item {
                Item::Dir(name) => writer
                    .add_directory(*name, SimpleFileOptions::default())
                    .unwrap(),
                Item::File(name, content, mode) => {
                    writer
                        .start_file(*name, SimpleFileOptions::default().unix_permissions(*mode))
                        .unwrap();
                    writer.write_all(content).unwrap();
                }
                Item::Link(name, target) => writer
                    .add_symlink(*name, *target, SimpleFileOptions::default())
                    .unwrap(),
                Item::Hard(..) | Item::Fifo(..) => {}
            }
        }
        writer.finish().unwrap().into_inner()
    }

    /// Extrait `bytes` (format `kind`) dans un dossier neuf.
    fn extract(
        bytes: &[u8],
        kind: Kind,
        rules: Rules,
    ) -> (tempfile::TempDir, io::Result<Extracted>) {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("archive");
        std::fs::write(&archive, bytes).unwrap();
        let dest = dir.path().join("out");
        std::fs::create_dir(&dest).unwrap();
        let result = extract_tree(&archive, kind, &dest, rules, &AtomicBool::new(false));
        (dir, result)
    }

    fn refused(bytes: &[u8], kind: Kind) -> String {
        let (dir, result) = extract(bytes, kind, Rules::of(false));
        let error = result.expect_err("extraction refusée");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{error}");
        // Rien n'est écrit hors du dossier d'arrivée.
        let mut names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["archive", "out"]);
        error.to_string()
    }

    #[test]
    fn kinds_follow_the_extension() {
        assert_eq!(Kind::of("a.tar.gz"), Some(Kind::TarGz));
        assert_eq!(Kind::of("a.ZIP"), Some(Kind::Zip));
        assert_eq!(Kind::of("a.tar.xz"), None);
        assert_eq!(Kind::of("a.tar"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_tar_keeps_the_tree_the_modes_and_the_inner_links() {
        use std::os::unix::fs::PermissionsExt;
        let bytes = tar_gz(&[
            Item::Dir("lot/"),
            Item::File("lot/BUNDLE.json", b"{}", 0o644),
            Item::Dir("lot/python/bin/"),
            Item::File("lot/python/bin/python3.12", b"ELF", 0o755),
            // Lien avant sa cible, et lien vers un dossier voisin.
            Item::Link("lot/python/bin/python3", "python3.12"),
            Item::File("lot/share/a/adm", b"term", 0o644),
            Item::Link("lot/share/1/1178", "../a/adm"),
            Item::File("./lot/app/coli", b"#!/usr/bin/env python3\n", 0o755),
        ]);
        let (dir, result) = extract(&bytes, Kind::TarGz, Rules::of(false));
        assert_eq!(
            result.unwrap(),
            Extracted {
                bytes: 2 + 3 + 4 + 23,
                files: 4,
                links: 2
            }
        );
        let out = dir.path().join("out/lot");
        let mode = |path: &str| {
            std::fs::metadata(out.join(path))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("python/bin/python3.12"), 0o755);
        assert_eq!(mode("app/coli"), 0o755);
        assert_eq!(mode("BUNDLE.json"), 0o644);
        // Les liens sont restés des liens, relatifs.
        assert_eq!(
            std::fs::read_link(out.join("python/bin/python3")).unwrap(),
            Path::new("python3.12")
        );
        assert_eq!(
            std::fs::read(out.join("python/bin/python3")).unwrap(),
            b"ELF"
        );
        assert_eq!(std::fs::read(out.join("share/1/1178")).unwrap(), b"term");
        assert_eq!(
            lot_root(&dir.path().join("out"), "BUNDLE.json").unwrap(),
            out
        );
    }

    #[test]
    fn a_zip_keeps_the_tree_and_the_modes() {
        let bytes = zip(&[
            Item::Dir("python/"),
            Item::File("python/python.exe", b"MZ", 0o755),
            Item::File("app\\coli", b"script", 0o644),
            Item::File("BUNDLE.json", b"{}", 0o644),
        ]);
        let (dir, result) = extract(&bytes, Kind::Zip, Rules::of(true));
        assert_eq!(
            result.unwrap(),
            Extracted {
                bytes: 10,
                files: 3,
                links: 0
            }
        );
        let out = dir.path().join("out");
        assert_eq!(std::fs::read(out.join("python/python.exe")).unwrap(), b"MZ");
        // `\` lu comme un séparateur.
        assert_eq!(std::fs::read(out.join("app/coli")).unwrap(), b"script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &str| {
                std::fs::metadata(out.join(path))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777
            };
            assert_eq!(mode("python/python.exe"), 0o755);
            assert_eq!(mode("app/coli"), 0o644);
        }
        // Lot sans dossier de tête : la racine est le dossier lui-même.
        assert_eq!(lot_root(&out, "BUNDLE.json").unwrap(), out);
        assert!(lot_root(&out, "engine-component.json").is_err());
    }

    #[test]
    fn paths_leaving_the_folder_are_refused() {
        for name in [
            "../escape",
            "lot/../../escape",
            "/abs/escape",
            "C:/escape",
            "lot/a:stream",
            "lot/NUL",
        ] {
            for kind in [Kind::TarGz, Kind::Zip] {
                let items = [
                    Item::File("lot/ok", b"ok", 0o644),
                    Item::File(name, b"bad", 0o644),
                ];
                let bytes = match kind {
                    Kind::TarGz => tar_gz(&items),
                    Kind::Zip => zip(&items),
                };
                let error = refused(&bytes, kind);
                // Le zip refuse lui-même certains noms à la lecture.
                assert!(
                    error.contains("unsafe path") || kind == Kind::Zip,
                    "{name}: {error}"
                );
            }
        }
        // Dossier sortant.
        assert!(refused(&tar_gz(&[Item::Dir("../outside/")]), Kind::TarGz).contains("unsafe"));
    }

    #[test]
    fn links_leaving_the_folder_are_refused() {
        for (name, target) in [
            ("lot/evil", "/etc/passwd"),
            ("lot/evil", "../../outside"),
            ("evil", ".."),
            ("lot/evil", "a/../../../outside"),
            ("lot/evil", "C:\\Windows"),
            ("lot/evil", ""),
        ] {
            let bytes = tar_gz(&[Item::File("lot/ok", b"ok", 0o644), Item::Link(name, target)]);
            let error = refused(&bytes, Kind::TarGz);
            assert!(
                error.contains("link leaving") || error.contains("unreadable link"),
                "{target}: {error}"
            );
        }
        // Un fichier écrit « à travers » un lien : le lien n'existe pas
        // encore quand le fichier est écrit, puis sa création échoue.
        let bytes = tar_gz(&[
            Item::Dir("lot/real/"),
            Item::Link("lot/alias", "real"),
            Item::File("lot/alias/file", b"x", 0o644),
        ]);
        let (_dir, result) = extract(&bytes, Kind::TarGz, Rules::of(false));
        assert!(result.is_err());
    }

    /// Une chaîne de liens dont chaque maillon paraît interne mais qui, une
    /// fois résolue par le système, sort du dossier : refusée par le
    /// contrôle final ; un lien mort aussi.
    #[cfg(unix)]
    #[test]
    fn a_chain_of_links_that_leaves_or_a_dead_link_is_refused() {
        // `lot/x/up` mène au dossier d'arrivée (permis). `c`, lu au pied de
        // la lettre, descend (`lot/x/up/../archive` : profondeur 3) ; résolu
        // par le système, `up/..` est le dossier AU-DESSUS, où l'archive de
        // l'essai existe.
        let bytes = tar_gz(&[
            Item::Dir("lot/x/"),
            Item::Link("lot/x/up", "../.."),
            Item::Link("c", "lot/x/up/../archive"),
        ]);
        assert!(link_stays_inside(Path::new("c"), "lot/x/up/../archive"));
        let error = refused(&bytes, Kind::TarGz);
        assert!(error.contains("link leaving"), "{error}");
        let dead = tar_gz(&[
            Item::File("lot/ok", b"ok", 0o644),
            Item::Link("lot/dead", "nowhere"),
        ]);
        assert!(refused(&dead, Kind::TarGz).contains("link leaving"));
    }

    #[test]
    fn special_files_hard_links_and_zip_links_are_refused() {
        let hard = tar_gz(&[
            Item::File("lot/a", b"a", 0o644),
            Item::Hard("lot/b", "lot/a"),
        ]);
        assert!(refused(&hard, Kind::TarGz).contains("hard link"));
        let fifo = tar_gz(&[Item::Fifo("lot/pipe")]);
        assert!(refused(&fifo, Kind::TarGz).contains("special file"));
        let link = zip(&[Item::File("a", b"a", 0o644), Item::Link("b", "a")]);
        assert!(refused(&link, Kind::Zip).contains("link"));
    }

    #[test]
    fn duplicates_and_bounds_are_enforced() {
        let twice = [
            Item::File("lot/a", b"1", 0o644),
            Item::File("lot/a", b"2", 0o644),
        ];
        assert!(refused(&tar_gz(&twice), Kind::TarGz).contains("duplicate"));
        // Casse : doublon sous Windows seulement.
        let case = [
            Item::File("lot/2621A", b"1", 0o644),
            Item::File("lot/2621a", b"2", 0o644),
        ];
        let (_dir, strict) = extract(&tar_gz(&case), Kind::TarGz, Rules::of(true));
        assert!(strict.unwrap_err().to_string().contains("duplicate"));
        // Nombre d'entrées et taille extraite.
        let many = [
            Item::File("a", b"1", 0o644),
            Item::File("b", b"2", 0o644),
            Item::File("c", b"3", 0o644),
        ];
        for (kind, bytes) in [(Kind::TarGz, tar_gz(&many)), (Kind::Zip, zip(&many))] {
            let few = Rules {
                max_entries: 2,
                ..Rules::of(false)
            };
            let (_dir, result) = extract(&bytes, kind, few);
            assert!(result.unwrap_err().to_string().contains("too many"));
            let small = Rules {
                max_total: 2,
                ..Rules::of(false)
            };
            let (_dir, result) = extract(&bytes, kind, small);
            assert!(result.unwrap_err().to_string().contains("too large"));
            let exact = Rules {
                max_entries: 3,
                max_total: 3,
                ..Rules::of(false)
            };
            let (_dir, result) = extract(&bytes, kind, exact);
            assert_eq!(result.unwrap().files, 3);
        }
    }

    #[test]
    fn a_cancelled_extraction_stops() {
        let bytes = tar_gz(&[Item::File("a", b"1", 0o644)]);
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("archive");
        std::fs::write(&archive, bytes).unwrap();
        let dest = dir.path().join("out");
        std::fs::create_dir(&dest).unwrap();
        let error = extract_tree(
            &archive,
            Kind::TarGz,
            &dest,
            Rules::of(false),
            &AtomicBool::new(true),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(!dest.join("a").exists());
    }

    #[test]
    fn link_targets_are_read_component_by_component() {
        let inside = |link: &str, target: &str| link_stays_inside(Path::new(link), target);
        assert!(inside("python/bin/python3", "python3.12"));
        assert!(inside("share/terminfo/1/1178", "../a/adm1178"));
        assert!(inside("a/b/c", "../../x"));
        assert!(inside("a/b", "./c//d"));
        assert!(!inside("a/b/c", "../../../x"));
        assert!(!inside("a", ".."));
        assert!(!inside("a/b", "x/../../../y"));
        assert!(!inside("a/b", "/etc"));
        assert!(!inside("a/b", "..\\..\\x"));
        assert!(!inside("a/b", "c:x"));
        assert!(!inside("a/b", ""));
    }
}
