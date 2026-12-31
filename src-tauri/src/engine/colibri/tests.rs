//! Essais du pack Colibrì : archives factices construites ici (tar.gz et
//! zip), serveur de fichiers en processus (`Range`, coupure, blocage) ;
//! aucun accès au réseau réel, aucun fichier du pack exécuté.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::archive::tests::{Item, tar_gz, zip};
use super::manager::{ColibriError, Failure, Sources, install_from, needed_bytes};
use super::pins::{Archive, Pins};
use super::*;
use crate::error::AppError;

const VERSION: &str = "9.9.9";

/// Système de la machine d'essai : celui du pack d'essai qu'un essai
/// installe quand il lui faut seulement « un pack installable » (.tar.gz à
/// liens sous Linux, .zip sous Windows).
#[cfg(windows)]
const HOST: Platform = Platform::Windows;
#[cfg(not(windows))]
const HOST: Platform = Platform::Linux;

/// Systèmes dont le pack d'essai s'installe sur cette machine : le lot de
/// Windows (.zip sans lien) partout ; celui de Linux (l'interpréteur y est
/// un lien symbolique, avec un droit d'exécution) sous Unix seulement,
/// l'extraction refusant tout lien sous Windows (`windows.rs`).
#[cfg(unix)]
const INSTALLABLE: [Platform; 2] = [Platform::Linux, Platform::Windows];
#[cfg(not(unix))]
const INSTALLABLE: [Platform; 1] = [Platform::Windows];

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Octets pseudo-aléatoires (incompressibles : l'archive reste grosse).
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

/// `engine-component.json` de `files` (chemin, contenu).
fn component(version: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let files: Vec<serde_json::Value> = files
        .iter()
        .map(|(path, content)| {
            serde_json::json!({
                "path": path,
                "sha256": sha256(content),
                "bytes": content.len(),
            })
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "id": "colibri-engine",
        "version": version,
        "flavor": "vulkan",
        "engines": ["qwen36"],
        "files": files,
    }))
    .unwrap()
}

fn bundle(version: &str, python: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "component": "colibri-terminal",
        "version": version,
        "launcher": "bin/colibri",
        "python_path": python,
    }))
    .unwrap()
}

const QWEN36: &[u8] = b"\x7fELF fake qwen36 engine";
const SHADER: &[u8] = b"\x03\x02\x23\x07 spir-v";
const README: &[u8] = b"Colibri engine\n";
const COLI_SCRIPT: &[u8] = b"#!/usr/bin/env python3\nprint('never run')\n";

/// Fichiers du moteur listés par son manifeste.
const ENGINE_FILES: [(&str, &[u8]); 3] = [
    ("README.txt", README),
    ("qwen36", QWEN36),
    ("shaders/chain_moe.spv", SHADER),
];

/// Archive du lot « terminal » : sous Linux, un .tar.gz à dossier de tête,
/// interpréteur atteint par un lien (comme la vraie) ; sous Windows, un
/// .zip sans dossier de tête ni lien.
fn terminal_archive(platform: Platform, python_body: &[u8]) -> Vec<u8> {
    match platform {
        Platform::Linux => tar_gz(&[
            Item::Dir("colibri-terminal/"),
            Item::File(
                "colibri-terminal/BUNDLE.json",
                &bundle(VERSION, "python/bin/python3"),
                0o644,
            ),
            Item::File("colibri-terminal/LICENSE", b"Apache-2.0", 0o644),
            Item::Dir("colibri-terminal/python/bin/"),
            Item::File("colibri-terminal/python/bin/python3.12", python_body, 0o755),
            Item::Link("colibri-terminal/python/bin/python3", "python3.12"),
            Item::File("colibri-terminal/python/share/a/adm", b"t", 0o644),
            Item::Link("colibri-terminal/python/share/1/1178", "../a/adm"),
            Item::File("colibri-terminal/app/coli", COLI_SCRIPT, 0o755),
        ]),
        Platform::Windows => zip(&[
            Item::File("BUNDLE.json", &bundle(VERSION, "python\\python.exe"), 0o644),
            Item::Dir("python/"),
            Item::File("python/python.exe", python_body, 0o644),
            Item::File("app/coli", COLI_SCRIPT, 0o644),
        ]),
    }
}

/// Archive du moteur, à dossier de tête sur les deux systèmes ; `qwen36` :
/// contenu du programme (le manifeste liste toujours [`QWEN36`]).
fn engine_archive(platform: Platform, qwen36: &[u8]) -> Vec<u8> {
    let manifest = component(VERSION, &ENGINE_FILES);
    let items = [
        Item::Dir("colibri-engine/"),
        Item::File("colibri-engine/engine-component.json", &manifest, 0o644),
        Item::File("colibri-engine/README.txt", README, 0o644),
        Item::File("colibri-engine/qwen36", qwen36, 0o755),
        Item::Dir("colibri-engine/shaders/"),
        Item::File("colibri-engine/shaders/chain_moe.spv", SHADER, 0o644),
    ];
    archive_of(platform, &items)
}

/// Archive quelconque au format de `platform`.
fn archive_of(platform: Platform, items: &[Item<'_>]) -> Vec<u8> {
    match platform {
        Platform::Linux => tar_gz(items),
        Platform::Windows => zip(items),
    }
}

fn extension(platform: Platform) -> &'static str {
    match platform {
        Platform::Linux => "tar.gz",
        Platform::Windows => "zip",
    }
}

/// Épingles des archives `terminal` et `engine` données.
fn pins_for(platform: Platform, terminal: &[u8], engine: &[u8]) -> Pins {
    let archive = |lot: &str, bytes: &[u8]| Archive {
        file: format!("colibri-{lot}-{VERSION}.{}", extension(platform)),
        size: bytes.len() as u64,
        sha256: sha256(bytes),
    };
    Pins {
        version: VERSION.to_owned(),
        // Jamais joint : les essais donnent toujours leur adresse.
        url: "https://colibri.invalid/".to_owned(),
        homepage: "https://github.com/JustVugg/colibri".to_owned(),
        terminal: archive("terminal", terminal),
        engine: archive("engine", engine),
    }
}

/// Pack factice complet : épingles, et les deux archives (nom, contenu).
/// Le lot « terminal » pèse environ 300 Ko (téléchargement observable).
fn fixture(platform: Platform) -> (Pins, [(String, Vec<u8>); 2]) {
    let terminal = terminal_archive(platform, &noise(300_000));
    let engine = engine_archive(platform, QWEN36);
    let pins = pins_for(platform, &terminal, &engine);
    let files = [
        (pins.terminal.file.clone(), terminal),
        (pins.engine.file.clone(), engine),
    ];
    (pins, files)
}

/// Range les archives dans `<racine>/downloads`, comme la file.
fn put_downloads(root: &Path, files: &[(String, Vec<u8>)]) {
    let downloads = root.join(DOWNLOADS);
    std::fs::create_dir_all(&downloads).unwrap();
    for (name, bytes) in files {
        std::fs::write(downloads.join(name), bytes).unwrap();
    }
}

fn no_missing_library() -> Option<&'static str> {
    None
}

fn missing_libgomp() -> Option<&'static str> {
    Some(pack::LIBGOMP)
}

/// Installation directe depuis des archives déjà rangées.
fn install(root: &Path, platform: Platform, pins: &Pins) -> Result<(), Failure> {
    install_from(
        root,
        platform,
        pins,
        &no_missing_library,
        &AtomicBool::new(false),
    )
}

/// Installation de deux archives quelconques (épingles calculées sur
/// elles) : le résultat et la racine.
fn install_archives(
    platform: Platform,
    terminal: Vec<u8>,
    engine: Vec<u8>,
) -> (tempfile::TempDir, Pins, Result<(), Failure>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    let pins = pins_for(platform, &terminal, &engine);
    put_downloads(
        &root,
        &[
            (pins.terminal.file.clone(), terminal),
            (pins.engine.file.clone(), engine),
        ],
    );
    let result = install(&root, platform, &pins);
    (dir, pins, result)
}

/// Rien d'installé ni de laissé en cours d'assemblage, et rien d'écrit à
/// côté de la racine du pack.
fn assert_nothing_installed(dir: &tempfile::TempDir, pins: &Pins) {
    let root = dir.path().join("colibri");
    assert!(pack::installed(&root, pins).is_none());
    assert!(!root.join(VERSION).exists());
    assert!(!root.join(format!("{VERSION}.part")).exists());
    let around: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(around, ["colibri"]);
}

/// Les deux formats sous Unix ; sous Windows le .zip seulement (le lot de
/// Linux ne s'y installe jamais : [`INSTALLABLE`]).
#[test]
fn both_formats_install_with_the_tree_kept_and_verified() {
    for platform in INSTALLABLE {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("colibri");
        let (pins, files) = fixture(platform);
        put_downloads(&root, &files);
        // Reste d'une ancienne version, et dossier d'un lot suivant.
        std::fs::create_dir_all(root.join("2.4.0/terminal")).unwrap();
        std::fs::create_dir_all(root.join("models/qwen")).unwrap();
        install(&root, platform, &pins).unwrap();
        let installed = pack::installed(&root, &pins).expect("pack installé");
        assert_eq!(installed.version, VERSION);
        assert_eq!(installed.dir, root.join(VERSION));
        // Arborescence gardée, dossier de tête des archives retiré.
        let python = match platform {
            Platform::Linux => "terminal/python/bin/python3",
            Platform::Windows => "terminal/python/python.exe",
        };
        assert_eq!(installed.python, root.join(VERSION).join(python));
        assert_eq!(installed.coli, root.join(VERSION).join("terminal/app/coli"));
        assert_eq!(installed.engine_dir, root.join(VERSION).join("engine"));
        assert_eq!(
            installed.shaders_dir,
            root.join(VERSION).join("engine/shaders")
        );
        assert_eq!(
            std::fs::read(installed.engine_dir.join("qwen36")).unwrap(),
            QWEN36
        );
        assert_eq!(std::fs::read(&installed.coli).unwrap(), COLI_SCRIPT);
        assert_eq!(std::fs::read(&installed.python).unwrap(), noise(300_000));
        assert!(installed.bytes > 300_000);
        #[cfg(unix)]
        if platform == Platform::Linux {
            // Droit d'exécution repris de l'archive, lien gardé.
            assert!(crate::process::is_executable(&installed.python));
            assert!(crate::process::is_executable(
                &installed.engine_dir.join("qwen36")
            ));
            assert!(!crate::process::is_executable(
                &installed.engine_dir.join("README.txt")
            ));
            assert!(
                std::fs::symlink_metadata(&installed.python)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
        }
        // Archives et ancienne version effacées, assemblage fini ; le
        // dossier d'un autre usage est gardé.
        assert!(!root.join(DOWNLOADS).exists());
        assert!(!root.join("2.4.0").exists());
        assert!(!root.join(format!("{VERSION}.part")).exists());
        assert!(root.join("models/qwen").is_dir());
        // Rien d'autre que les deux lots et la marque.
        let mut names: Vec<String> = std::fs::read_dir(root.join(VERSION))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, [pack::VERIFIED, "engine", "terminal"]);
    }
}

/// Une archive qui n'a pas l'empreinte épinglée est refusée AVANT toute
/// extraction : la suite (recherche de la bibliothèque, extraction) n'est
/// jamais atteinte, l'archive fausse est effacée, l'autre gardée.
#[test]
fn a_wrong_checksum_is_refused_before_any_extraction() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    let (pins, mut files) = fixture(Platform::Linux);
    // Même taille, un octet changé dans le moteur (seconde archive).
    let last = files[1].1.len() - 1;
    files[1].1[last] ^= 0xff;
    put_downloads(&root, &files);
    let reached = std::cell::Cell::new(false);
    let failure = install_from(
        &root,
        Platform::Linux,
        &pins,
        &|| {
            reached.set(true);
            None
        },
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert_eq!(failure.code, ColibriError::Checksum);
    assert_eq!(failure.detail, pins.engine.file);
    assert!(!reached.get(), "la suite a été atteinte");
    assert_nothing_installed(&dir, &pins);
    assert!(root.join(DOWNLOADS).join(&pins.terminal.file).exists());
    assert!(!root.join(DOWNLOADS).join(&pins.engine.file).exists());

    // Taille fausse : même refus.
    let (pins, mut files) = fixture(Platform::Linux);
    files[0].1.push(0);
    put_downloads(&root, &files);
    let failure = install(&root, Platform::Linux, &pins).unwrap_err();
    assert_eq!(failure.code, ColibriError::Checksum);
    assert_eq!(failure.detail, pins.terminal.file);
}

#[test]
fn unsafe_archives_are_refused_and_nothing_is_installed() {
    let good_engine = || engine_archive(Platform::Linux, QWEN36);
    let cases: Vec<(&str, Vec<Item<'_>>)> = vec![
        (
            "chemin sortant",
            vec![
                Item::File("lot/BUNDLE.json", b"{}", 0o644),
                Item::File("../../escape", b"x", 0o644),
            ],
        ),
        (
            "chemin absolu",
            vec![Item::File("/tmp/chatonlm-colibri-escape", b"x", 0o644)],
        ),
        (
            "lien sortant",
            vec![
                Item::File("lot/BUNDLE.json", b"{}", 0o644),
                Item::Link("lot/python", "../../../outside"),
            ],
        ),
        (
            "lien absolu",
            vec![Item::Link("lot/python", "/usr/bin/python3")],
        ),
        ("lien physique", vec![Item::Hard("lot/a", "/etc/passwd")]),
        ("fichier spécial", vec![Item::Fifo("lot/pipe")]),
    ];
    for (case, items) in cases {
        let (dir, pins, result) = install_archives(Platform::Linux, tar_gz(&items), good_engine());
        let failure = result.expect_err(case);
        assert_eq!(failure.code, ColibriError::Extraction, "{case}");
        assert!(failure.detail.starts_with(&pins.terminal.file), "{case}");
        assert_nothing_installed(&dir, &pins);
    }
    // Zip : lien refusé, chemin sortant refusé.
    for items in [
        vec![
            Item::File("BUNDLE.json", b"{}", 0o644),
            Item::Link("python", "elsewhere"),
        ],
        vec![Item::File("..\\..\\escape", b"x", 0o644)],
    ] {
        let (dir, pins, result) = install_archives(
            Platform::Windows,
            zip(&items),
            engine_archive(Platform::Windows, QWEN36),
        );
        assert_eq!(result.unwrap_err().code, ColibriError::Extraction);
        assert_nothing_installed(&dir, &pins);
    }
    // Archive sans manifeste, ou qui n'en est pas une.
    let (dir, pins, result) = install_archives(
        Platform::Linux,
        tar_gz(&[Item::File("lot/README", b"x", 0o644)]),
        good_engine(),
    );
    let failure = result.unwrap_err();
    assert_eq!(failure.code, ColibriError::Extraction);
    assert!(
        failure.detail.contains("BUNDLE.json missing"),
        "{failure:?}"
    );
    assert_nothing_installed(&dir, &pins);
    let (dir, pins, result) =
        install_archives(Platform::Linux, b"not an archive".to_vec(), good_engine());
    assert_eq!(result.unwrap_err().code, ColibriError::Extraction);
    assert_nothing_installed(&dir, &pins);
}

/// Un fichier du moteur altéré (l'archive, elle, a bien l'empreinte
/// épinglée) est vu par `engine-component.json` ; de même un fichier
/// absent, un manifeste d'une autre version, un interpréteur absent. Dans
/// chaque format qui s'installe sur cette machine ([`INSTALLABLE`]).
#[test]
fn a_pack_that_does_not_match_its_manifests_is_not_installed() {
    for platform in INSTALLABLE {
        let good_terminal = || terminal_archive(platform, b"python");
        let pack = |items: &[Item<'_>]| archive_of(platform, items);
        let verification = |terminal: Vec<u8>, engine: Vec<u8>, expected: &str| {
            let (dir, pins, result) = install_archives(platform, terminal, engine);
            let failure = result.expect_err(expected);
            assert_eq!(failure.code, ColibriError::Verification, "{failure:?}");
            assert!(failure.detail.contains(expected), "{failure:?}");
            assert_nothing_installed(&dir, &pins);
        };
        // Même taille, contenu changé : empreinte.
        let mut altered = QWEN36.to_vec();
        altered[5] ^= 1;
        verification(
            good_terminal(),
            engine_archive(platform, &altered),
            "qwen36: wrong SHA-256",
        );
        // Tronqué : taille.
        verification(
            good_terminal(),
            engine_archive(platform, &QWEN36[..4]),
            "qwen36: size",
        );
        // Fichier listé absent, chemin sortant, shaders absents, autre
        // version.
        let manifest = component(VERSION, &ENGINE_FILES);
        verification(
            good_terminal(),
            pack(&[
                Item::File("e/engine-component.json", &manifest, 0o644),
                Item::File("e/README.txt", README, 0o644),
                Item::File("e/shaders/chain_moe.spv", SHADER, 0o644),
            ]),
            "qwen36 missing",
        );
        // Fichier listé remplacé par un lien : un .tar.gz seulement (un
        // .zip à lien est refusé dès l'extraction), donc sous Unix.
        if platform == Platform::Linux {
            verification(
                good_terminal(),
                tar_gz(&[
                    Item::File("e/engine-component.json", &manifest, 0o644),
                    Item::File("e/README.txt", README, 0o644),
                    Item::File("e/real", QWEN36, 0o755),
                    Item::Link("e/qwen36", "real"),
                    Item::File("e/shaders/chain_moe.spv", SHADER, 0o644),
                ]),
                "qwen36 is not a regular file",
            );
        }
        let escaping = component(VERSION, &[("../terminal/app/coli", COLI_SCRIPT)]);
        verification(
            good_terminal(),
            pack(&[Item::File("e/engine-component.json", &escaping, 0o644)]),
            "unsafe path",
        );
        let no_shaders = component(VERSION, &[("qwen36", QWEN36)]);
        verification(
            good_terminal(),
            pack(&[
                Item::File("e/engine-component.json", &no_shaders, 0o644),
                Item::File("e/qwen36", QWEN36, 0o755),
            ]),
            "shaders missing",
        );
        let other = component("1.0.0", &[("qwen36", QWEN36)]);
        verification(
            good_terminal(),
            pack(&[Item::File("e/engine-component.json", &other, 0o644)]),
            "version 1.0.0",
        );
        // Lot « terminal » : interpréteur absent, non exécutable, `coli`
        // absent, `python_path` sortant, autre version.
        let engine = || engine_archive(platform, QWEN36);
        let terminal = |python: &str, items: &[Item<'_>]| {
            let manifest = bundle(VERSION, python);
            let mut all = vec![Item::File("t/BUNDLE.json", &manifest, 0o644)];
            all.extend_from_slice(items);
            pack(&all)
        };
        verification(
            terminal(
                "python/bin/python3",
                &[Item::File("t/app/coli", b"c", 0o755)],
            ),
            engine(),
            "interpreter missing",
        );
        // Le droit d'exécution n'est exigé que du lot de Linux (Windows
        // n'en a pas).
        if platform == Platform::Linux {
            verification(
                terminal(
                    "py",
                    &[
                        Item::File("t/py", b"p", 0o644),
                        Item::File("t/app/coli", b"c", 0o755),
                    ],
                ),
                engine(),
                "interpreter not executable",
            );
        }
        verification(
            terminal("py", &[Item::File("t/py", b"p", 0o755)]),
            engine(),
            "app/coli missing",
        );
        verification(
            terminal("../engine/qwen36", &[Item::File("t/app/coli", b"c", 0o755)]),
            engine(),
            "interpreter missing",
        );
        verification(
            pack(&[
                Item::File("t/BUNDLE.json", &bundle("1.0.0", "py"), 0o644),
                Item::File("t/py", b"p", 0o755),
                Item::File("t/app/coli", b"c", 0o755),
            ]),
            engine(),
            "version 1.0.0",
        );
    }
}

/// Un échec laisse intact le pack déjà installé.
#[test]
fn a_failed_installation_keeps_the_installed_pack() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    let (pins, files) = fixture(HOST);
    put_downloads(&root, &files);
    install(&root, HOST, &pins).unwrap();
    // Nouvelles archives, moteur altéré : refusé, l'ancien pack sert encore.
    let mut altered = QWEN36.to_vec();
    altered[0] ^= 1;
    let bad = engine_archive(HOST, &altered);
    let bad_pins = pins_for(HOST, &files[0].1, &bad);
    put_downloads(
        &root,
        &[files[0].clone(), (bad_pins.engine.file.clone(), bad)],
    );
    let failure = install(&root, HOST, &bad_pins).unwrap_err();
    assert_eq!(failure.code, ColibriError::Verification);
    let installed = pack::installed(&root, &pins).expect("ancien pack gardé");
    assert_eq!(
        std::fs::read(installed.engine_dir.join("qwen36")).unwrap(),
        QWEN36
    );
    assert!(!root.join(format!("{VERSION}.part")).exists());
}

/// Sous Linux, la bibliothèque du système est exigée avant l'extraction
/// (archives gardées pour le nouvel essai) ; Windows ne la cherche pas. Le
/// refus du lot de Linux, qui précède toute extraction, est essayé sur les
/// deux systèmes ; son installation réussie, sous Unix seulement.
#[test]
fn a_missing_system_library_blocks_the_installation_on_linux_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    let (pins, files) = fixture(Platform::Linux);
    put_downloads(&root, &files);
    let failure = install_from(
        &root,
        Platform::Linux,
        &pins,
        &missing_libgomp,
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert_eq!(
        failure,
        Failure {
            code: ColibriError::MissingLibrary,
            detail: "libgomp.so.1".into()
        }
    );
    assert_nothing_installed(&dir, &pins);
    for archive in pins.archives() {
        assert!(root.join(DOWNLOADS).join(&archive.file).exists());
    }
    // Bibliothèque installée entre-temps : le même dossier s'installe.
    #[cfg(unix)]
    {
        install(&root, Platform::Linux, &pins).unwrap();
        assert!(pack::installed(&root, &pins).is_some());
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    let (pins, files) = fixture(Platform::Windows);
    put_downloads(&root, &files);
    install_from(
        &root,
        Platform::Windows,
        &pins,
        &missing_libgomp,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(pack::installed(&root, &pins).is_some());
}

#[test]
fn a_cancelled_installation_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    let (pins, files) = fixture(Platform::Linux);
    put_downloads(&root, &files);
    let failure = install_from(
        &root,
        Platform::Linux,
        &pins,
        &no_missing_library,
        &AtomicBool::new(true),
    )
    .unwrap_err();
    assert_eq!(failure.code, ColibriError::Cancelled);
    assert_nothing_installed(&dir, &pins);
    // Archives gardées : la reprise ne retélécharge rien.
    assert!(root.join(DOWNLOADS).join(&pins.terminal.file).exists());
}

/// Recherche de `libgomp.so.1` sans rien exécuter : fonction pure sur une
/// liste de dossiers, fichiers `ld.so.conf`, sortie de `ldconfig -p`. Ce
/// qui demande un lien symbolique ou un chemin absolu à la façon d'Unix
/// (`/…`, seule forme lue dans `ld.so.conf`) ne tourne que sous Unix ; le
/// reste, pur, sur les deux systèmes.
#[test]
fn the_system_library_is_looked_up_in_the_linker_folders() {
    let dir = tempfile::tempdir().unwrap();
    let (empty, lib64, custom) = (
        dir.path().join("empty"),
        dir.path().join("lib64"),
        dir.path().join("opt/gcc/lib"),
    );
    for folder in [&empty, &lib64, &custom] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let dirs = [empty.clone(), dir.path().join("absent"), lib64.clone()];
    assert_eq!(pack::find_library(pack::LIBGOMP, &dirs), None);
    std::fs::write(lib64.join("libgomp.so.1.0.0"), b"so").unwrap();
    // Seul le nom exact compte (SONAME), pas un fichier voisin.
    assert_eq!(pack::find_library(pack::LIBGOMP, &dirs), None);
    // Un dossier de ce nom n'est pas la bibliothèque.
    std::fs::create_dir(empty.join(pack::LIBGOMP)).unwrap();
    assert_eq!(pack::find_library(pack::LIBGOMP, &dirs), None);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("libgomp.so.1.0.0", lib64.join(pack::LIBGOMP)).unwrap();
        assert_eq!(
            pack::find_library(pack::LIBGOMP, &dirs),
            Some(lib64.join(pack::LIBGOMP))
        );
        // Lien mort : absente.
        std::fs::remove_file(lib64.join("libgomp.so.1.0.0")).unwrap();
        assert_eq!(pack::find_library(pack::LIBGOMP, &dirs), None);
    }

    // ld.so.conf : dossiers absolus seulement, commentaires et `include`
    // laissés.
    let conf = "# comment\ninclude /etc/ld.so.conf.d/*.conf\n/opt/a/lib\n  /opt/b/lib # note\nrelative/lib\n\n";
    assert_eq!(
        pack::ld_conf_dirs(conf),
        [PathBuf::from("/opt/a/lib"), PathBuf::from("/opt/b/lib")]
    );
    // Dossiers usuels, puis ceux de <etc>/ld.so.conf et de ld.so.conf.d.
    let etc = dir.path().join("etc");
    std::fs::create_dir_all(etc.join("ld.so.conf.d")).unwrap();
    std::fs::write(etc.join("ld.so.conf"), "/opt/main/lib\n").unwrap();
    std::fs::write(
        etc.join("ld.so.conf.d/gcc.conf"),
        format!("{}\n/usr/lib\n", custom.display()),
    )
    .unwrap();
    std::fs::write(etc.join("ld.so.conf.d/ignored.txt"), "/opt/ignored\n").unwrap();
    let dirs = pack::library_dirs(&etc);
    assert_eq!(dirs[0], PathBuf::from("/usr/lib"));
    assert!(dirs.contains(&PathBuf::from("/usr/lib/x86_64-linux-gnu")));
    assert!(dirs.contains(&PathBuf::from("/opt/main/lib")));
    assert!(!dirs.contains(&PathBuf::from("/opt/ignored")));
    assert_eq!(
        dirs.iter()
            .filter(|dir| *dir == Path::new("/usr/lib"))
            .count(),
        1
    );
    // Le dossier de l'essai, listé dans `ld.so.conf.d` : sous Unix (sous
    // Windows son chemin, `C:\…`, n'est pas une ligne de dossier).
    #[cfg(unix)]
    {
        assert!(dirs.contains(&custom));
        // Dossiers de l'essai seulement (la machine a peut-être la sienne).
        let ours: Vec<PathBuf> = dirs
            .into_iter()
            .filter(|folder| folder.starts_with(dir.path()))
            .collect();
        assert_eq!(pack::find_library(pack::LIBGOMP, &ours), None);
        std::fs::write(custom.join(pack::LIBGOMP), b"so").unwrap();
        assert_eq!(
            pack::find_library(pack::LIBGOMP, &ours),
            Some(custom.join(pack::LIBGOMP))
        );
    }

    // ldconfig -p.
    let output = "1234 libs found in cache `/etc/ld.so.cache'\n\tlibgomp.so.1 (libc6,x86-64) => /usr/lib/libgomp.so.1\n\tlibz.so.1 (libc6,x86-64) => /usr/lib/libz.so.1\n";
    assert!(pack::ldconfig_lists(output, "libgomp.so.1"));
    assert!(!pack::ldconfig_lists(output, "libgomp.so.2"));
    // Autre architecture, ou nom plus long : pas elle.
    let other = "\tlibgomp.so.1 (libc6) => /usr/lib32/libgomp.so.1\n\tlibgomp.so.1.0.0 (libc6,x86-64) => /x\n";
    assert!(!pack::ldconfig_lists(other, "libgomp.so.1"));
}

#[test]
fn version_folders_are_told_from_the_other_folders() {
    for name in ["2.5.0", "2.5.0.part", "10.0.0-rc1"] {
        assert!(pack::is_version_dir(name), "{name}");
    }
    for name in [
        "downloads",
        "models",
        "run",
        "disabled",
        ".part",
        "v2",
        "2.5/0",
    ] {
        assert!(!pack::is_version_dir(name), "{name}");
    }
}

/// Place demandée : les archives, et le pack extrait (quatre fois plus).
#[test]
fn the_space_needed_counts_the_archives_and_the_extraction() {
    let pins = pins::parse(
        include_str!("../../../../packaging/colibri.env"),
        Platform::Linux,
    )
    .unwrap();
    assert_eq!(needed_bytes(&pins), 5 * (99_142_724 + 20_160_066));
}

// ───────────────────────── gestionnaire (file, état) ─────────────────────────

/// Ce que le serveur fait de la PREMIÈRE requête d'un fichier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum First {
    /// Envoie ce nombre d'octets, puis ferme la connexion.
    Cut(usize),
    /// Envoie ce nombre d'octets, puis ne dit plus rien.
    Stall(usize),
}

type Requests = Arc<parking_lot::Mutex<Vec<(String, usize)>>>;

/// Serveur HTTP de fichiers (chemin → contenu), `Range` compris ; note
/// chaque requête (chemin, premier octet demandé).
async fn serve(
    files: HashMap<String, Vec<u8>>,
    first: HashMap<String, First>,
) -> (String, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let files = Arc::new(files);
    let first = Arc::new(parking_lot::Mutex::new(first));
    let requests: Requests = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let seen = requests.clone();
    tauri::async_runtime::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let files = files.clone();
            let seen = seen.clone();
            let first = first.clone();
            tauri::async_runtime::spawn(async move {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    if stream.read(&mut byte).await.unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let path = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                let start: usize = head
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("range")
                            .then(|| value.trim().to_owned())
                    })
                    .and_then(|range| {
                        range
                            .strip_prefix("bytes=")?
                            .trim_end_matches('-')
                            .parse()
                            .ok()
                    })
                    .unwrap_or(0);
                seen.lock().push((path.clone(), start));
                let Some(body) = files.get(&path) else {
                    let _ = stream
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    return;
                };
                let head = if start > 0 {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n",
                        body.len() - start,
                        body.len() - 1,
                        body.len()
                    )
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                };
                let _ = stream.write_all(head.as_bytes()).await;
                let special = first.lock().remove(&path);
                match special {
                    Some(First::Cut(count)) => {
                        let _ = stream.write_all(&body[start..start + count]).await;
                        let _ = stream.flush().await;
                    }
                    Some(First::Stall(count)) => {
                        let _ = stream.write_all(&body[start..start + count]).await;
                        let _ = stream.flush().await;
                        tokio::time::sleep(Duration::from_secs(600)).await;
                    }
                    None => {
                        let _ = stream.write_all(&body[start..]).await;
                    }
                }
            });
        }
    });
    (url, requests)
}

type Statuses = Arc<parking_lot::Mutex<Vec<ColibriStatus>>>;

/// Dernier état émis, dès qu'il convient (borne de 60 s : disque lent des
/// essais, voir le même attente du pack CUDA).
async fn wait_for(statuses: &Statuses, ready: impl Fn(&ColibriStatus) -> bool) -> ColibriStatus {
    for _ in 0..3000 {
        if let Some(status) = statuses.lock().last().filter(|status| ready(status)) {
            return status.clone();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("état attendu jamais vu : {:?}", statuses.lock().last());
}

struct Bench {
    _dir: tempfile::TempDir,
    root: PathBuf,
    pins: Pins,
    pack: Pack,
    colibri: Colibri,
    statuses: Statuses,
    requests: Requests,
}

impl Bench {
    fn asked(&self, file: &str) -> Vec<usize> {
        self.requests
            .lock()
            .iter()
            .filter(|(path, _)| path == &format!("/dl/{file}"))
            .map(|(_, start)| *start)
            .collect()
    }
}

/// Gestionnaire face à un serveur qui sert le pack factice de `platform`.
async fn bench(
    platform: Platform,
    first: impl FnOnce(&Pins) -> HashMap<String, First>,
    sources: impl FnOnce(Sources) -> Sources,
) -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    let (pins, files) = fixture(platform);
    let served = files
        .iter()
        .map(|(name, bytes)| (format!("/dl/{name}"), bytes.clone()))
        .collect();
    let (url, requests) = serve(served, first(&pins)).await;
    let statuses: Statuses = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let seen = statuses.clone();
    let pack = Pack::fixed(root.clone(), platform, pins.clone());
    let colibri = Colibri::with_sources(
        pack.clone(),
        move |status| seen.lock().push(status.clone()),
        sources(Sources {
            url: Some(format!("{url}/dl/")),
            free_space: Some(1 << 40),
            missing_library: no_missing_library,
            read_timeout: Duration::from_secs(60),
        }),
    );
    Bench {
        _dir: dir,
        root,
        pins,
        pack,
        colibri,
        statuses,
        requests,
    }
}

fn no_first(_: &Pins) -> HashMap<String, First> {
    HashMap::new()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_manager_downloads_verifies_installs_toggles_and_removes_the_pack() {
    for platform in INSTALLABLE {
        let bench = bench(platform, no_first, |sources| sources).await;
        let (colibri, pins) = (&bench.colibri, &bench.pins);
        let first = colibri.status();
        assert!(first.supported);
        assert_eq!(first.phase, ColibriPhase::Absent);
        assert_eq!(first.version, VERSION);
        // Taille montrée : celle des épingles.
        assert_eq!(first.download_bytes, pins.terminal.size + pins.engine.size);
        assert_eq!(first.homepage, "https://github.com/JustVugg/colibri");
        assert!(first.enabled && !first.active && first.error.is_none());
        assert_eq!(bench.pack.runtime(), None);
        // Sans accord : refus, rien de téléchargé.
        assert!(matches!(
            colibri.install(false).await,
            Err(AppError::Invalid(_))
        ));
        assert!(bench.requests.lock().is_empty());
        colibri.install(true).await.unwrap();
        let done = wait_for(&bench.statuses, |status| {
            status.phase == ColibriPhase::Installed
        })
        .await;
        assert!(done.active && done.enabled);
        assert_eq!((done.error, done.error_detail.clone()), (None, None));
        assert!(done.installed_bytes.unwrap() > 300_000);
        assert!(!done.stale);
        // Téléchargement (progression bornée par le total), puis
        // vérification, puis installé ; jamais de retour en arrière.
        let phases: Vec<ColibriPhase> = {
            let mut phases: Vec<ColibriPhase> = bench
                .statuses
                .lock()
                .iter()
                .map(|status| status.phase)
                .collect();
            phases.dedup();
            phases
        };
        assert_eq!(
            phases,
            [
                ColibriPhase::Downloading,
                ColibriPhase::Verifying,
                ColibriPhase::Installed
            ]
        );
        for status in bench.statuses.lock().iter() {
            if status.phase == ColibriPhase::Downloading {
                assert_eq!(status.total_bytes, first.download_bytes);
                assert!(status.completed_bytes <= status.total_bytes);
            }
        }
        // Les deux archives, une fois chacune, depuis le début.
        assert_eq!(bench.asked(&pins.terminal.file), [0]);
        assert_eq!(bench.asked(&pins.engine.file), [0]);
        assert_eq!(bench.requests.lock().len(), 2);
        // Chemins pour les lots suivants.
        let runtime = bench.pack.runtime().expect("pack utilisable");
        assert_eq!(runtime.version, VERSION);
        assert!(runtime.python.is_file() && runtime.coli.is_file());
        assert!(runtime.engine_dir.join("qwen36").is_file());
        assert_eq!(runtime.shaders_dir, runtime.engine_dir.join("shaders"));
        assert!(
            runtime
                .python
                .starts_with(bench.root.join(VERSION).join("terminal"))
        );
        // Coupé : plus donné aux lancements, marque sur le disque.
        colibri.set_enabled(false).unwrap();
        let off = wait_for(&bench.statuses, |status| !status.enabled).await;
        assert!(!off.active);
        assert_eq!(off.phase, ColibriPhase::Installed);
        assert!(bench.root.join("disabled").is_file());
        assert_eq!(bench.pack.runtime(), None);
        colibri.set_enabled(true).unwrap();
        assert!(
            wait_for(&bench.statuses, |status| status.enabled)
                .await
                .active
        );
        assert!(bench.pack.runtime().is_some());
        // Retiré : étape « retrait » vue, puis plus rien, réglage remis.
        colibri.set_enabled(false).unwrap();
        colibri.remove().await.unwrap();
        let removed = wait_for(&bench.statuses, |status| {
            status.phase == ColibriPhase::Absent
        })
        .await;
        assert!(removed.enabled, "le réglage repart à zéro");
        assert!(!removed.active);
        assert!(
            bench
                .statuses
                .lock()
                .iter()
                .any(|status| status.phase == ColibriPhase::Removing && !status.active)
        );
        assert!(!bench.root.exists());
        assert_eq!(bench.pack.runtime(), None);
    }
}

/// Coupure du réseau au milieu d'une archive : échec « réseau », morceau
/// gardé ; la nouvelle demande reprend par `Range` là où il s'est arrêté.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_download_cut_by_the_network_resumes_where_it_stopped() {
    const RECEIVED: usize = 100_000;
    let bench = bench(
        HOST,
        |pins| HashMap::from([(format!("/dl/{}", pins.terminal.file), First::Cut(RECEIVED))]),
        |sources| sources,
    )
    .await;
    let (colibri, pins) = (&bench.colibri, &bench.pins);
    colibri.install(true).await.unwrap();
    let failed = wait_for(&bench.statuses, |status| status.error.is_some()).await;
    assert_eq!(failed.error, Some(ColibriError::Network));
    assert_eq!(failed.phase, ColibriPhase::Absent);
    assert!(failed.error_detail.is_some());
    let part = bench
        .root
        .join(DOWNLOADS)
        .join(format!("{}.part", pins.terminal.file));
    assert_eq!(std::fs::metadata(&part).unwrap().len(), RECEIVED as u64);
    // Le moteur n'a pas été demandé (un fichier à la fois, dans l'ordre).
    assert_eq!(bench.asked(&pins.engine.file), Vec::<usize>::new());

    colibri.install(true).await.unwrap();
    let done = wait_for(&bench.statuses, |status| {
        status.phase == ColibriPhase::Installed
    })
    .await;
    assert_eq!(done.error, None);
    assert_eq!(bench.asked(&pins.terminal.file), [0, RECEIVED]);
    assert_eq!(bench.asked(&pins.engine.file), [0]);
    assert!(bench.pack.runtime().is_some());
}

/// Annulation pendant le téléchargement : état « annulé », morceau gardé,
/// rien d'installé ; la nouvelle demande reprend et finit.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_download_stops_and_can_be_resumed() {
    const RECEIVED: usize = 150_000;
    let bench = bench(
        HOST,
        |pins| {
            HashMap::from([(
                format!("/dl/{}", pins.terminal.file),
                First::Stall(RECEIVED),
            )])
        },
        |sources| sources,
    )
    .await;
    let (colibri, pins) = (&bench.colibri, &bench.pins);
    colibri.install(true).await.unwrap();
    let midway = wait_for(&bench.statuses, |status| {
        status.phase == ColibriPhase::Downloading && status.completed_bytes == RECEIVED as u64
    })
    .await;
    assert_eq!(midway.error, None);
    // Une seconde demande pendant le téléchargement ne fait rien.
    colibri.install(true).await.unwrap();
    assert_eq!(bench.requests.lock().len(), 1);
    colibri.cancel();
    let cancelled = wait_for(&bench.statuses, |status| {
        status.phase == ColibriPhase::Absent
    })
    .await;
    assert_eq!(cancelled.error, Some(ColibriError::Cancelled));
    assert_eq!(cancelled.error_detail, None);
    assert!(pack::installed(&bench.root, pins).is_none());
    assert!(!bench.root.join(VERSION).exists());

    colibri.install(true).await.unwrap();
    let done = wait_for(&bench.statuses, |status| {
        status.phase == ColibriPhase::Installed
    })
    .await;
    assert_eq!(done.error, None);
    assert_eq!(bench.asked(&pins.terminal.file), [0, RECEIVED]);
}

/// Place insuffisante : dite avant tout téléchargement.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn not_enough_space_is_said_before_downloading() {
    let needed = needed_bytes(&fixture(HOST).0);
    // Marge de 100 Mio du contrôle commun : juste en dessous, refus.
    let margin = 100 * 1024 * 1024;
    let bench = bench(HOST, no_first, |sources| Sources {
        free_space: Some(needed + margin - 1),
        ..sources
    })
    .await;
    bench.colibri.install(true).await.unwrap();
    let failed = wait_for(&bench.statuses, |status| status.error.is_some()).await;
    assert_eq!(failed.error, Some(ColibriError::Space));
    assert_eq!(failed.phase, ColibriPhase::Absent);
    assert!(failed.error_detail.is_some());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(bench.requests.lock().is_empty());

    // Juste assez : installé.
    let enough = self::bench(HOST, no_first, |sources| Sources {
        free_space: Some(needed + margin),
        ..sources
    })
    .await;
    enough.colibri.install(true).await.unwrap();
    wait_for(&enough.statuses, |status| {
        status.phase == ColibriPhase::Installed
    })
    .await;
}

/// Échecs de l'assemblage vus par la page : empreinte (archive servie
/// altérée), bibliothèque du système, fichier retiré de la Release.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn installation_failures_reach_the_page_as_codes() {
    // Bibliothèque absente : code dédié, nom en détail, archives gardées,
    // puis réussite sans retéléchargement.
    let bench = bench(Platform::Linux, no_first, |sources| Sources {
        missing_library: missing_libgomp,
        ..sources
    })
    .await;
    bench.colibri.install(true).await.unwrap();
    let failed = wait_for(&bench.statuses, |status| status.error.is_some()).await;
    assert_eq!(failed.error, Some(ColibriError::MissingLibrary));
    assert_eq!(failed.error_detail.as_deref(), Some("libgomp.so.1"));
    assert_eq!(failed.phase, ColibriPhase::Absent);
    assert!(!failed.active);
    assert!(
        bench
            .root
            .join(DOWNLOADS)
            .join(&bench.pins.terminal.file)
            .exists()
    );

    // Archive servie qui n'est pas celle de l'épingle (même taille).
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    let (pins, mut files) = fixture(Platform::Linux);
    files[0].1[10] ^= 0xff;
    let served = files
        .iter()
        .map(|(name, bytes)| (format!("/dl/{name}"), bytes.clone()))
        .collect();
    let (url, requests) = serve(served, HashMap::new()).await;
    let statuses: Statuses = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let seen = statuses.clone();
    let colibri = Colibri::with_sources(
        Pack::fixed(root.clone(), Platform::Linux, pins.clone()),
        move |status| seen.lock().push(status.clone()),
        Sources {
            url: Some(format!("{url}/dl")),
            free_space: None,
            missing_library: no_missing_library,
            read_timeout: Duration::from_secs(60),
        },
    );
    colibri.install(true).await.unwrap();
    let failed = wait_for(&statuses, |status| status.error.is_some()).await;
    assert_eq!(failed.error, Some(ColibriError::Checksum));
    assert_eq!(
        failed.error_detail.as_deref(),
        Some(pins.terminal.file.as_str())
    );
    assert!(pack::installed(&root, &pins).is_none());
    assert!(!root.join(VERSION).exists());
    assert!(!root.join(format!("{VERSION}.part")).exists());
    // L'archive fausse est partie : un nouvel essai la redemande.
    colibri.install(true).await.unwrap();
    wait_for(&statuses, |status| {
        status.error.is_some()
            && requests
                .lock()
                .iter()
                .filter(|(path, _)| path.ends_with(&pins.terminal.file))
                .count()
                == 2
    })
    .await;

    // Fichier retiré de la Release (404) : échec « réseau », rien installé.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    let (url, _) = serve(HashMap::new(), HashMap::new()).await;
    let statuses: Statuses = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let seen = statuses.clone();
    let colibri = Colibri::with_sources(
        Pack::fixed(root.clone(), Platform::Linux, pins.clone()),
        move |status| seen.lock().push(status.clone()),
        Sources {
            url: Some(format!("{url}/dl")),
            ..Sources::default()
        },
    );
    colibri.install(true).await.unwrap();
    let failed = wait_for(&statuses, |status| status.error.is_some()).await;
    assert_eq!(failed.error, Some(ColibriError::Network));
    assert_eq!(failed.phase, ColibriPhase::Absent);
}

/// Retrait pendant une installation : il attend la fin de l'assemblage, et
/// le pack n'est plus donné à un lancement pendant ce temps.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removal_waits_for_the_installation_and_hides_the_pack() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    let (pins, files) = fixture(HOST);
    put_downloads(&root, &files);
    install(&root, HOST, &pins).unwrap();
    let pack = Pack::fixed(root.clone(), HOST, pins.clone());
    let colibri = Colibri::with_sources(pack.clone(), |_| {}, Sources::default());
    assert!(pack.runtime().is_some());
    assert_eq!(colibri.status().phase, ColibriPhase::Installed);
    colibri.hold_install();
    let removing = {
        let colibri = colibri.clone();
        tokio::spawn(async move { colibri.remove().await })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!removing.is_finished(), "retiré pendant l'installation");
    assert!(root.join(VERSION).exists());
    assert_eq!(pack.runtime(), None);
    assert_eq!(colibri.status().phase, ColibriPhase::Removing);
    colibri.release_install();
    removing.await.unwrap().unwrap();
    assert!(!root.exists());
    assert_eq!(colibri.status().phase, ColibriPhase::Absent);
    // Réinstallé : de nouveau donné.
    put_downloads(&root, &files);
    install(&root, HOST, &pins).unwrap();
    assert!(pack.runtime().is_some());
}

/// Un pack d'une autre version est signalé (à remplacer) ; un système sans
/// pack le dit et refuse l'installation.
#[tokio::test]
async fn a_stale_pack_and_an_unsupported_system_are_told() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    let (pins, _) = fixture(Platform::Linux);
    std::fs::create_dir_all(root.join("2.4.0/engine")).unwrap();
    let colibri = Colibri::with_sources(
        Pack::fixed(root.clone(), Platform::Linux, pins),
        |_| {},
        Sources::default(),
    );
    let status = colibri.status();
    assert!(status.stale && !status.active);
    assert_eq!(status.phase, ColibriPhase::Absent);
    // Un assemblage abandonné ou le dossier d'un autre usage : pas périmé.
    std::fs::remove_dir_all(root.join("2.4.0")).unwrap();
    std::fs::create_dir_all(root.join("9.9.9.part")).unwrap();
    std::fs::create_dir_all(root.join("models")).unwrap();
    assert!(!colibri.status().stale);

    let none = Colibri::with_sources(Pack::unsupported(root), |_| {}, Sources::default());
    let status = none.status();
    assert!(!status.supported);
    assert_eq!(status.download_bytes, 0);
    assert_eq!(status.phase, ColibriPhase::Absent);
    assert!(matches!(
        none.install(true).await,
        Err(AppError::Invalid(_))
    ));
}

/// Preuve sur les VRAIES archives de Linux, si elles sont sur le disque
/// (`.tools/colibri-proof/dl`, jamais téléchargées ici) : empreintes
/// épinglées, extraction (7 144 entrées, 1 049 liens internes), contrôle
/// des 97 fichiers du moteur. Rien n'est exécuté. À la main :
/// `cargo test … engine::colibri::tests::real_linux -- --ignored`.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "vraies archives (120 Mo) : à la main"]
fn real_linux_archives_install_and_verify() {
    let proof = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.tools/colibri-proof/dl");
    let pins = pins::parse(
        include_str!("../../../../packaging/colibri.env"),
        Platform::Linux,
    )
    .unwrap();
    if !pins
        .archives()
        .iter()
        .all(|a| proof.join(&a.file).is_file())
    {
        eprintln!("real archives missing, test skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    std::fs::create_dir_all(root.join(DOWNLOADS)).unwrap();
    for archive in pins.archives() {
        std::fs::copy(
            proof.join(&archive.file),
            root.join(DOWNLOADS).join(&archive.file),
        )
        .unwrap();
    }
    let started = std::time::Instant::now();
    install_from(
        &root,
        Platform::Linux,
        &pins,
        &super::missing_library,
        &AtomicBool::new(false),
    )
    .unwrap();
    let installed = pack::installed(&root, &pins).expect("pack installé");
    eprintln!(
        "installed in {:.1} s: {} bytes, python {}",
        started.elapsed().as_secs_f64(),
        installed.bytes,
        installed.python.display()
    );
    assert_eq!(installed.version, "2.5.0");
    assert!(crate::process::is_executable(&installed.python));
    assert!(installed.coli.is_file());
    assert!(crate::process::is_executable(
        &installed.engine_dir.join("qwen36")
    ));
    assert!(installed.shaders_dir.join("chain_moe.spv").is_file());
    assert!(installed.bytes > 350_000_000);
}

/// Les vraies archives Windows de la version épinglée, installées par le
/// chemin de code Windows depuis n'importe quel système
/// (`.tools/colibri-proof/dl-win`) : empreintes épinglées, extraction des zip
/// (5 107 et 98 entrées, aucun lien), contrôle des 97 fichiers du moteur,
/// interpréteur trouvé par `python_path`. Rien n'est exécuté. À la main :
/// `cargo test … engine::colibri::tests::real_windows -- --ignored`.
#[test]
#[ignore = "vraies archives (99 Mo) : à la main"]
fn real_windows_archives_install_and_verify() {
    let proof = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.tools/colibri-proof/dl-win");
    let pins = pins::parse(
        include_str!("../../../../packaging/colibri.env"),
        Platform::Windows,
    )
    .unwrap();
    if !pins
        .archives()
        .iter()
        .all(|a| proof.join(&a.file).is_file())
    {
        eprintln!("real archives missing, test skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("colibri");
    std::fs::create_dir_all(root.join(DOWNLOADS)).unwrap();
    for archive in pins.archives() {
        std::fs::copy(
            proof.join(&archive.file),
            root.join(DOWNLOADS).join(&archive.file),
        )
        .unwrap();
    }
    install_from(
        &root,
        Platform::Windows,
        &pins,
        &|| None,
        &AtomicBool::new(false),
    )
    .unwrap();
    let installed = pack::installed(&root, &pins).expect("pack installé");
    eprintln!(
        "installed: {} bytes, python {}",
        installed.bytes,
        installed.python.display()
    );
    assert_eq!(installed.version, "2.5.0");
    assert!(installed.python.ends_with("python/python.exe"));
    assert!(installed.python.is_file());
    assert!(installed.coli.is_file());
    assert!(
        installed
            .coli
            .parent()
            .unwrap()
            .join("tools/gguf_import.py")
            .is_file()
    );
    assert!(installed.engine_dir.join("qwen36.exe").is_file());
    assert!(installed.engine_dir.join("qwen38.exe").is_file());
    assert!(installed.shaders_dir.join("chain_moe.spv").is_file());
    assert!(installed.bytes > 250_000_000);
}
