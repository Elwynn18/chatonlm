//! Lancement CONFINÉ de Colibrì (contrat 119 § 2 ; preuve :
//! `.tools/colibri-proof/bench/confine.sh`) : l'interpréteur Python du pack
//! appelé directement (`-B -E -s`), dans un environnement VIDÉ où tout ce
//! que Colibrì écrit va sous le dossier des données de l'app.
//!
//! - Environnement ([`environment`], pur) : rien d'hérité, sauf `PATH`
//!   (celui du système : le lanceur appelle `nvidia-smi` et `ldd`) et, sous
//!   Windows, `SystemRoot`. `HOME`, `TMPDIR`, `XDG_CACHE_HOME`,
//!   `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `COLI_SETUP_HOME` (et sous Windows
//!   `TEMP`, `TMP`, `LOCALAPPDATA`, `USERPROFILE`) → sous
//!   `<données>/engine/colibri/run/` ([`Dirs`]) ; `COLI_EVENT_LOG` →
//!   `<données>/logs/colibri-gpu.log` ; `COLI_ENGINE_DIR`, `COLI_VK_SHADERS`,
//!   `COLIBRI_TERMINAL=1`, `PYTHONNOUSERSITE=1`, `PYTHONDONTWRITEBYTECODE=1` ;
//!   la clé par `COLI_API_KEY` (32 octets aléatoires, jamais en argument).
//!   Jamais `CLUSTER_*`, `COLIBRI_FEED_*`, `COLI_ENV_STRICT`, `COLI_DEBUG`,
//!   `COLI_TOOL_TRACE`, `COLI_ALLOW_INSECURE_BIND` (liste `FORBIDDEN`, essayée).
//! - Arguments ([`serve_args`], pur) : `serve --model <import> --host
//!   127.0.0.1 --port <port> --ctx <contexte> --auto-tier --gpu auto`
//!   (`--gpu none` sur le processeur). Jamais `setup`, `launch`, `start`,
//!   `update`, `web`, `tune`.
//! - Processus ([`spawn`]) : port libre (`process::pick_port`), groupe à lui
//!   et `PR_SET_PDEATHSIG` (Linux), Job Object (Windows), sans fenêtre,
//!   dossier de travail `run/`, sorties recopiées dans
//!   `<données>/logs/colibri-<modèle>.log` (16 Mio, l'ancien en `.1`, comme
//!   le journal de llama) : le serveur et son moteur écrivent une vingtaine
//!   de lignes par réponse.
//! - Prêt ([`wait_ready`]) : `/health` sondé (`inference::health_colibri` :
//!   ce qui prouve que c'est notre serveur y est expliqué) ; 503 = moteur
//!   mort que le serveur relance sans fin : traité comme un plantage.
//! - Arrêt : demandé poliment (`os::request_stop` : SIGTERM au seul Python
//!   sous Linux, fichier `<TMP>/coli-serve-<port>.stop` sous Windows), le
//!   serveur fermant lui-même son moteur (son ENFANT, que le signal de mort
//!   du parent ne suit pas) ; attendu [`STOP_GRACE`] (45 s : 30 + 5 + 5 dans
//!   son code, plus une marge), puis tout le groupe (ou le Job) est tué. À
//!   la fin de l'app, l'attente est ramenée au délai d'arrêt ordinaire.
//!
//! Ce qui n'est PAS prouvé : tout le chemin Windows (personne n'a de
//! machine : ni le lot, ni `python.exe -B -E -s`, ni le fichier d'arrêt, ni
//! le Job autour du moteur) ; le lancement sur la carte dans cet
//! environnement vidé (la preuve confinée et l'essai réel sont sur le
//! processeur ; la mesure sur la carte, `bench/colibri.sh`, gardait
//! l'environnement du bureau).

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use super::families::Family;
use super::{ColibriRuntime, Pack, os};
use crate::engine::launch::{self, Exited, NotReady, Process, Stop};
use crate::engine::{Stopping, Timing, journal, options};
use crate::inference::{self, ColibriHealth, Endpoint};
use crate::os_util::NoWindow;
use crate::process::{
    Spawner, desktop_changes, isolate, no_core_dump, pick_port, rotate_log, scrub, spawn_with,
};

/// Dossier d'exécution sous la racine du pack (`<données>/engine/colibri`).
pub const RUN_DIR: &str = "run";
/// Dossier des modèles importés sous la racine du pack.
pub const MODELS_DIR: &str = "models";
/// Journal des événements de la carte (`COLI_EVENT_LOG`), sous
/// `<données>/logs`.
pub const EVENT_LOG: &str = "colibri-gpu.log";
/// Journal de l'import d'un modèle, sous `<données>/logs`.
pub const IMPORT_LOG: &str = "colibri-import.log";

/// Attente de l'arrêt poli du serveur : il ferme l'entrée de son moteur et
/// l'attend 30 s, puis `terminate` 5 s, puis `kill` 5 s.
pub const STOP_GRACE: Duration = Duration::from_secs(45);

/// Import d'un GGUF (quelques secondes, sans réseau) : au-delà, abandon.
pub const IMPORT_TIMEOUT: Duration = Duration::from_secs(300);

/// `PATH` donné sous Linux quand l'app n'en a pas.
const DEFAULT_PATH: &str = "/usr/local/bin:/usr/bin:/bin";

/// Variables jamais posées (réseau, grappe, traces, liaison hors de la
/// machine) : préfixes et noms.
#[cfg(test)]
pub const FORBIDDEN: &[&str] = &[
    "CLUSTER_",
    "COLIBRI_FEED_",
    "COLI_ENV_STRICT",
    "COLI_DEBUG",
    "COLI_TOOL_TRACE",
    "COLI_ALLOW_INSECURE_BIND",
];

/// Sous-commandes de `coli` jamais appelées (réseau, installation, page
/// web, mesure longue).
#[cfg(test)]
pub const FORBIDDEN_COMMANDS: &[&str] = &["setup", "launch", "start", "update", "web", "tune"];

/// Colibrì pour le moteur de texte (`engine::Config::colibri`).
#[derive(Clone, Debug)]
pub struct Settings {
    /// Pack sur le disque (partagé avec l'écran du moteur).
    pub pack: Pack,
    /// Tout modèle d'une architecture servie va à Colibrì
    /// (`CHATONLM_COLIBRI_FORCE=1`, [`super::route::forced`]).
    pub force: bool,
    /// Attente de l'arrêt poli.
    pub stop_grace: Duration,
    pub import_timeout: Duration,
    /// Essais : lot imposé (sans pack installé) ; arguments placés avant
    /// ceux de Python (relance du binaire d'essai sur le faux) ; variable
    /// qui porte les vrais arguments ; variables ajoutées en dernier.
    pub runtime: Option<ColibriRuntime>,
    pub prefix_args: Vec<OsString>,
    pub args_in_env: Option<String>,
    pub extra_env: Vec<(OsString, OsString)>,
}

impl Settings {
    /// Réglages de l'app : `data_dir` = dossier des données.
    pub fn new(data_dir: &Path) -> Settings {
        Settings {
            pack: Pack::new(data_dir.join("engine").join("colibri")),
            force: super::route::forced(),
            stop_grace: STOP_GRACE,
            import_timeout: IMPORT_TIMEOUT,
            runtime: None,
            prefix_args: Vec::new(),
            args_in_env: None,
            extra_env: Vec::new(),
        }
    }

    /// Lot utilisable maintenant (pack installé, vérifié, activé, pas en
    /// cours de retrait) ; le réglage coupé et le retrait valent aussi pour
    /// le lot imposé des essais.
    pub fn runtime(&self) -> Option<ColibriRuntime> {
        match &self.runtime {
            Some(runtime) if self.pack.enabled() && !self.pack.removing() => Some(runtime.clone()),
            Some(_) => None,
            None => self.pack.runtime(),
        }
    }

    pub fn dirs(&self, logs: &Path) -> Dirs {
        Dirs {
            root: self.pack.root().to_path_buf(),
            logs: logs.to_path_buf(),
        }
    }
}

/// Dossiers où Colibrì écrit, tous sous les données de l'app. Le retrait du
/// pack efface `root` en entier : le dossier d'exécution et les modèles
/// importés partent avec lui (ils ne servent qu'au pack ; un import se
/// refait en quelques secondes) ; les journaux, sous `logs`, restent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dirs {
    /// `<données>/engine/colibri`.
    pub root: PathBuf,
    /// `<données>/logs`.
    pub logs: PathBuf,
}

impl Dirs {
    pub fn run(&self) -> PathBuf {
        self.root.join(RUN_DIR)
    }
    pub fn home(&self) -> PathBuf {
        self.run().join("home")
    }
    pub fn tmp(&self) -> PathBuf {
        self.run().join("tmp")
    }
    pub fn cache(&self) -> PathBuf {
        self.run().join("cache")
    }
    pub fn config(&self) -> PathBuf {
        self.run().join("config")
    }
    pub fn data(&self) -> PathBuf {
        self.run().join("data")
    }
    pub fn setup(&self) -> PathBuf {
        self.run().join("setup")
    }
    /// Modèles importés (`<racine>/models/<clé>`).
    pub fn models(&self) -> PathBuf {
        self.root.join(MODELS_DIR)
    }
    pub fn event_log(&self) -> PathBuf {
        self.logs.join(EVENT_LOG)
    }

    /// Crée tout ce que l'environnement désigne (Colibrì n'y écrit que si
    /// le dossier existe : celui de `COLI_EVENT_LOG` surtout).
    pub fn create(&self) -> std::io::Result<()> {
        for dir in [
            self.home(),
            self.tmp(),
            self.cache(),
            self.config(),
            self.data(),
            self.setup(),
            self.models(),
            self.logs.clone(),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }
}

/// Le peu que le lancement garde de l'environnement de l'app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct System {
    /// `PATH` du système (Linux : celui de l'app, nettoyé de l'AppImage).
    pub path: Option<OsString>,
    /// `SystemRoot` (Windows : Python en a besoin pour ouvrir un port).
    pub system_root: Option<OsString>,
}

impl System {
    /// Lu dans l'environnement de l'app, nettoyé comme celui des programmes
    /// du bureau (`process::scrub` : dossiers de l'AppImage retirés).
    pub fn current() -> System {
        let mut environment: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
        let (appdir, nvidia_workaround) = desktop_changes();
        scrub(&mut environment, appdir.as_deref(), nvidia_workaround);
        let find = |name: &str| {
            environment
                .iter()
                .find(|(key, _)| key.to_string_lossy().eq_ignore_ascii_case(name))
                .map(|(_, value)| value.clone())
                .filter(|value| !value.is_empty())
        };
        System {
            path: find("PATH"),
            system_root: std::env::var_os("SystemRoot").filter(|value| !value.is_empty()),
        }
    }
}

/// Environnement COMPLET d'un processus de Colibrì (rien d'autre ne lui est
/// donné : la commande part d'un environnement vidé). `api_key` : `None`
/// pour l'import, qui n'ouvre aucun port. `windows` : variables de Windows
/// en plus, et `PATH` refait d'après `SystemRoot` (rien d'hérité).
pub fn environment(
    runtime: &ColibriRuntime,
    dirs: &Dirs,
    system: &System,
    api_key: Option<&str>,
    windows: bool,
) -> BTreeMap<OsString, OsString> {
    let mut env: BTreeMap<OsString, OsString> = BTreeMap::new();
    let mut set = |key: &str, value: &OsStr| {
        env.insert(key.into(), value.to_owned());
    };
    let path = |path: PathBuf| path.into_os_string();
    if windows {
        let root = system
            .system_root
            .clone()
            .unwrap_or_else(|| r"C:\Windows".into());
        let root_text = root.to_string_lossy().into_owned();
        set("SystemRoot", &root);
        set(
            "PATH",
            OsStr::new(&format!(
                r"{root_text}\System32;{root_text};{root_text}\System32\Wbem"
            )),
        );
        set("TEMP", &path(dirs.tmp()));
        set("TMP", &path(dirs.tmp()));
        set("LOCALAPPDATA", &path(dirs.data()));
        set("USERPROFILE", &path(dirs.home()));
    } else {
        set(
            "PATH",
            system
                .path
                .as_deref()
                .unwrap_or_else(|| OsStr::new(DEFAULT_PATH)),
        );
    }
    set("LANG", OsStr::new("C.UTF-8"));
    set("HOME", &path(dirs.home()));
    set("TMPDIR", &path(dirs.tmp()));
    set("XDG_CACHE_HOME", &path(dirs.cache()));
    set("XDG_CONFIG_HOME", &path(dirs.config()));
    set("XDG_DATA_HOME", &path(dirs.data()));
    set("COLI_SETUP_HOME", &path(dirs.setup()));
    set("COLI_EVENT_LOG", &path(dirs.event_log()));
    set("COLIBRI_TERMINAL", OsStr::new("1"));
    set("COLI_ENGINE_DIR", runtime.engine_dir.as_os_str());
    set("COLI_VK_SHADERS", runtime.shaders_dir.as_os_str());
    set("PYTHONNOUSERSITE", OsStr::new("1"));
    set("PYTHONDONTWRITEBYTECODE", OsStr::new("1"));
    // Le moteur ne garde pas la conversation sur le disque : sans cela il
    // écrit son contexte dans le dossier du modèle ([`KV_FILE`]) et le
    // reprend au lancement suivant, dans une autre conversation.
    set("KVSAVE", OsStr::new("0"));
    if let Some(key) = api_key {
        set("COLI_API_KEY", OsStr::new(key));
    }
    env
}

/// Options de l'interpréteur, avant le script : pas de `.pyc` écrit (`-B`),
/// aucune variable `PYTHON*` lue (`-E`), pas de dossier de l'utilisateur
/// (`-s`).
const PYTHON_FLAGS: [&str; 3] = ["-B", "-E", "-s"];

/// Arguments de l'interpréteur pour servir le modèle importé dans `import`
/// (sans la clé : elle passe par l'environnement).
pub fn serve_args(
    runtime: &ColibriRuntime,
    import: &Path,
    port: u16,
    ctx: u32,
    cpu: bool,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = PYTHON_FLAGS.iter().map(OsString::from).collect();
    args.push(runtime.coli.clone().into_os_string());
    args.push("serve".into());
    args.push("--model".into());
    args.push(import.as_os_str().to_owned());
    for arg in [
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "--ctx",
        &ctx.to_string(),
        "--auto-tier",
        "--gpu",
        if cpu { "none" } else { "auto" },
    ] {
        args.push(arg.into());
    }
    args
}

/// Outil d'import du lot « terminal », à côté de `coli`.
pub fn import_tool(runtime: &ColibriRuntime) -> PathBuf {
    runtime
        .coli
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join("tools")
        .join("gguf_import.py")
}

/// Arguments de l'interpréteur pour importer `gguf` dans `out`.
///
/// Écart au contrat 119 § 2, voulu : `coli import <gguf> --out <dossier>
/// --mode link --no-mtp` ne fait que lancer cet outil dans un second Python
/// (`sys.executable tools/gguf_import.py <gguf> <dossier> --mode link
/// --no-mtp`, `cmd_import` de `coli` 2.5.0), SANS `-E`, et n'a pas
/// d'option pour laisser le projecteur de vision : l'outil lie de lui-même
/// un `mmproj-*.gguf` trouvé à côté du modèle. L'app appelle donc l'outil
/// directement, avec les mêmes options plus `--no-mmproj` (texte seulement
/// dans ce lot), dans un seul Python confiné.
pub fn import_args(runtime: &ColibriRuntime, gguf: &Path, out: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = PYTHON_FLAGS.iter().map(OsString::from).collect();
    args.push(import_tool(runtime).into_os_string());
    args.push(gguf.as_os_str().to_owned());
    args.push(out.as_os_str().to_owned());
    for arg in ["--mode", "link", "--no-mtp", "--no-mmproj"] {
        args.push(arg.into());
    }
    args
}

/// Fichier qui demande son arrêt au serveur du port `port` (Windows : lu
/// toutes les 0,5 s) : `<TMP>/coli-serve-<port>.stop` (`serve_stopfile` de
/// `coli` 2.5.0 ; `<TMP>` = `tempfile.gettempdir()`, donc notre `TEMP`).
pub fn stop_file(tmp: &Path, port: u16) -> PathBuf {
    tmp.join(format!("coli-serve-{port}.stop"))
}

/// Nom du journal du serveur d'un modèle (`colibri-<modèle>.log`).
pub fn log_name(model: &str) -> String {
    format!("colibri-{}.log", journal::sanitized(model))
}

/// Dernières lignes d'un journal de Colibrì, pour dire pourquoi il a
/// échoué : les [`TAIL_LINES`] dernières lignes non vides, sans les
/// requêtes de la sonde, sur une ligne, [`TAIL_CHARS`] caractères au plus.
/// Texte libre d'un projet tiers : pour le diagnostic seulement, jamais lu
/// par la logique.
pub fn tail(log: &str) -> String {
    let lines: Vec<&str> = log
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.contains("\"GET /health "))
        .collect();
    let from = lines.len().saturating_sub(TAIL_LINES);
    let joined = lines[from..].join(" | ");
    let count = joined.chars().count();
    if count <= TAIL_CHARS {
        joined
    } else {
        let kept: String = joined.chars().skip(count - TAIL_CHARS).collect();
        format!("…{kept}")
    }
}

/// Contexte de conversation que le moteur de Colibrì sauve dans le dossier
/// du modèle importé quand `KVSAVE` ne vaut pas 0.
pub const KV_FILE: &str = ".coli_kv";

/// Efface un contexte de conversation resté dans le dossier importé (pack
/// lancé avant que la sauvegarde soit coupée, ou moteur qui l'ignorerait) :
/// une conversation ne reprend jamais celle d'un lancement précédent.
pub fn forget_conversation(import: &Path) {
    let _ = std::fs::remove_file(import.join(KV_FILE));
}

const TAIL_LINES: usize = 4;
const TAIL_CHARS: usize = 600;

/// Commande d'un processus de Colibrì : l'interpréteur du pack, dans
/// l'environnement `environment` et RIEN d'autre, depuis le dossier
/// d'exécution, sans fenêtre.
pub fn command(
    settings: &Settings,
    runtime: &ColibriRuntime,
    dirs: &Dirs,
    args: Vec<OsString>,
    mut environment: BTreeMap<OsString, OsString>,
) -> Command {
    let mut command = Command::new(&runtime.python);
    command.args(&settings.prefix_args);
    match &settings.args_in_env {
        Some(variable) => {
            let joined = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("\u{1f}");
            environment.insert(variable.into(), joined.into());
        }
        None => {
            command.args(&args);
        }
    }
    environment.extend(settings.extra_env.iter().cloned());
    command
        .env_clear()
        .envs(environment)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .current_dir(dirs.run())
        .no_window();
    command
}

/// Ce qu'il faut au lancement, venu du moteur.
pub(in crate::engine) struct Start<'a> {
    pub settings: &'a Settings,
    /// `<données>/logs`.
    pub logs: &'a Path,
    pub spawner: &'a parking_lot::Mutex<Option<Spawner>>,
    pub stopping: &'a Stopping,
    pub timing: &'a Timing,
    /// Vrai à la fin de l'app : l'arrêt poli est écourté.
    pub closed: watch::Receiver<bool>,
}

/// Lance le serveur de Colibrì sur le modèle importé dans `import`, sans
/// attendre qu'il soit prêt. `on_exit` est appelé une fois, à la fin du
/// processus.
pub(in crate::engine) async fn spawn(
    start: &Start<'_>,
    runtime: &ColibriRuntime,
    import: &Path,
    model: &str,
    ctx: u32,
    cpu: bool,
    on_exit: impl FnOnce(&Exited) + Send + 'static,
) -> Result<Arc<Process>, std::io::Error> {
    let dirs = start.settings.dirs(start.logs);
    dirs.create()?;
    let port = pick_port(None)?;
    let key = options::api_key();
    let endpoint = Endpoint::colibri(format!("http://127.0.0.1:{port}"), key.clone())
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    let log = dirs.logs.join(log_name(model));
    rotate_log(&log);
    let file = File::options()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&log)?;
    forget_conversation(import);
    // Un fichier d'arrêt laissé par un serveur précédent du même port.
    let stop_file = stop_file(&dirs.tmp(), port);
    let _ = std::fs::remove_file(&stop_file);
    let environment = environment(
        runtime,
        &dirs,
        &System::current(),
        Some(&key),
        cfg!(windows),
    );
    let mut command = command(
        start.settings,
        runtime,
        &dirs,
        serve_args(runtime, import, port, ctx, cpu),
        environment,
    );
    isolate(&mut command);
    no_core_dump(&mut command);
    let child = spawn_with(start.spawner, "chatonlm-llama", command).await?;
    let pid = child.id();
    Ok(launch::supervise(
        child,
        file,
        log,
        endpoint,
        start.timing,
        start.stopping.clone(),
        Stop::Gentle {
            ask: Box::new(move || os::request_stop(pid, &stop_file)),
            grace: start.settings.stop_grace,
            hurry: start.closed.clone(),
            hurried: start.timing.stop_grace,
        },
        on_exit,
    ))
}

/// Attend que le serveur soit prêt : `/health` avec notre clé rend ses
/// détails, et sans clé exactement `{"status":"ok"}`
/// ([`inference::health_colibri`]). Tant qu'il charge, le port accepte la
/// connexion sans répondre (lecture courte, puis nouveau sondage). 503 : le
/// moteur est mort ([`NotReady::EngineDown`]). `family` : la famille
/// attendue, comparée à celle que le serveur annonce (un écart est noté au
/// journal de l'app, sans refuser le serveur : la table des familles est
/// recopiée à la main).
pub(in crate::engine) async fn wait_ready(
    process: &Process,
    timing: &Timing,
    family: Family,
    cancelled: impl Fn() -> bool,
) -> Result<(), NotReady> {
    let deadline = tokio::time::Instant::now() + timing.ready_timeout;
    loop {
        if let Some(exited) = process.exited() {
            return Err(NotReady::Died(exited));
        }
        if cancelled() {
            return Err(NotReady::Cancelled);
        }
        match inference::health_colibri(&process.endpoint).await {
            ColibriHealth::Ready { arch } => {
                if arch != family.id() {
                    // i18n-ignore : journal.
                    crate::app_log!(
                        "chatonlm: Colibrì answers as the family {arch}, {} was expected",
                        family.id()
                    );
                }
                return Ok(());
            }
            ColibriHealth::EngineDown => return Err(NotReady::EngineDown),
            ColibriHealth::NotOurs => return Err(NotReady::NotOurs),
            ColibriHealth::Loading => {}
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(NotReady::Timeout);
        }
        process.exit_within(timing.ready_poll).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un contexte sauvé par un lancement précédent part avant le suivant ;
    /// le reste du dossier importé est gardé.
    #[test]
    fn a_saved_conversation_is_forgotten_before_a_launch() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(KV_FILE), b"tokens").unwrap();
        std::fs::write(dir.path().join("gguf.json"), b"{}").unwrap();
        forget_conversation(dir.path());
        assert!(!dir.path().join(KV_FILE).exists());
        assert!(dir.path().join("gguf.json").is_file());
        // Rien à effacer : sans effet.
        forget_conversation(dir.path());
    }

    fn runtime(root: &Path) -> ColibriRuntime {
        ColibriRuntime {
            version: "2.5.0".into(),
            python: root.join("2.5.0/terminal/python/bin/python3"),
            coli: root.join("2.5.0/terminal/app/coli"),
            engine_dir: root.join("2.5.0/engine"),
            shaders_dir: root.join("2.5.0/engine/shaders"),
        }
    }

    fn dirs() -> Dirs {
        Dirs {
            root: PathBuf::from("/d/engine/colibri"),
            logs: PathBuf::from("/d/logs"),
        }
    }

    fn text(env: &BTreeMap<OsString, OsString>) -> BTreeMap<String, String> {
        env.iter()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                )
            })
            .collect()
    }

    /// Chemin d'essai écrit à la façon de Linux (`/d/engine/colibri`) : les
    /// séparateurs que `Path::join` pose sur la machine d'essai (`\` sous
    /// Windows) sont ramenés à `/`, pour comparer aux mêmes valeurs
    /// attendues sur les deux systèmes. Sans effet sous Linux.
    fn slashes(path: &str) -> String {
        path.replace('\\', "/")
    }

    /// [`text`], valeurs passées par [`slashes`].
    fn portable(env: &BTreeMap<OsString, OsString>) -> BTreeMap<String, String> {
        text(env)
            .into_iter()
            .map(|(key, value)| (key, slashes(&value)))
            .collect()
    }

    /// L'environnement de Linux, variable par variable : exactement celui
    /// de la preuve (`confine.sh`), tout sous les données de l'app (essayé
    /// aussi sur une machine Windows : seuls les séparateurs y diffèrent).
    #[test]
    fn the_linux_environment_is_exactly_the_proven_one() {
        let dirs = dirs();
        let runtime = runtime(&dirs.root);
        let system = System {
            path: Some("/usr/bin:/bin".into()),
            system_root: None,
        };
        let env = portable(&environment(
            &runtime,
            &dirs,
            &system,
            Some("s3cret"),
            false,
        ));
        let expected: BTreeMap<String, String> = [
            ("PATH", "/usr/bin:/bin"),
            ("LANG", "C.UTF-8"),
            ("HOME", "/d/engine/colibri/run/home"),
            ("TMPDIR", "/d/engine/colibri/run/tmp"),
            ("XDG_CACHE_HOME", "/d/engine/colibri/run/cache"),
            ("XDG_CONFIG_HOME", "/d/engine/colibri/run/config"),
            ("XDG_DATA_HOME", "/d/engine/colibri/run/data"),
            ("COLI_SETUP_HOME", "/d/engine/colibri/run/setup"),
            ("COLI_EVENT_LOG", "/d/logs/colibri-gpu.log"),
            ("COLIBRI_TERMINAL", "1"),
            ("KVSAVE", "0"),
            ("COLI_ENGINE_DIR", "/d/engine/colibri/2.5.0/engine"),
            ("COLI_VK_SHADERS", "/d/engine/colibri/2.5.0/engine/shaders"),
            ("COLI_API_KEY", "s3cret"),
            ("PYTHONNOUSERSITE", "1"),
            ("PYTHONDONTWRITEBYTECODE", "1"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
        assert_eq!(env, expected);
        // Sans `PATH` dans l'app : celui du système par défaut ; l'import
        // n'a pas de clé.
        let bare = portable(&environment(
            &runtime,
            &dirs,
            &System::default(),
            None,
            false,
        ));
        assert_eq!(bare["PATH"], DEFAULT_PATH);
        assert!(!bare.contains_key("COLI_API_KEY"));
        assert_eq!(bare.len(), expected.len() - 1);
    }

    /// Sous Windows : les mêmes, plus `TEMP`, `TMP`, `LOCALAPPDATA`,
    /// `USERPROFILE` (sous le dossier d'exécution) et `SystemRoot`, avec un
    /// `PATH` refait (rien d'hérité de l'app). Les chemins attendus viennent
    /// de [`Dirs`], comme ceux de l'environnement : rien ne dépend ici des
    /// séparateurs de la machine d'essai.
    #[test]
    fn the_windows_environment_adds_its_own_variables() {
        let dirs = Dirs {
            root: PathBuf::from(r"C:\d\engine\colibri"),
            logs: PathBuf::from(r"C:\d\logs"),
        };
        let runtime = runtime(&dirs.root);
        let system = System {
            path: Some(r"C:\Users\me\bin".into()),
            system_root: Some(r"D:\WinNT".into()),
        };
        let env = text(&environment(&runtime, &dirs, &system, Some("k"), true));
        assert_eq!(env["SystemRoot"], r"D:\WinNT");
        assert_eq!(
            env["PATH"],
            r"D:\WinNT\System32;D:\WinNT;D:\WinNT\System32\Wbem"
        );
        let tmp = dirs.tmp().to_string_lossy().into_owned();
        assert_eq!(env["TEMP"], tmp);
        assert_eq!(env["TMP"], tmp);
        assert_eq!(env["TMPDIR"], tmp);
        assert_eq!(env["LOCALAPPDATA"], dirs.data().to_string_lossy());
        assert_eq!(env["USERPROFILE"], dirs.home().to_string_lossy());
        assert_eq!(env["HOME"], dirs.home().to_string_lossy());
        let mut names: Vec<&str> = env.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "COLIBRI_TERMINAL",
                "COLI_API_KEY",
                "COLI_ENGINE_DIR",
                "COLI_EVENT_LOG",
                "COLI_SETUP_HOME",
                "COLI_VK_SHADERS",
                "HOME",
                "KVSAVE",
                "LANG",
                "LOCALAPPDATA",
                "PATH",
                "PYTHONDONTWRITEBYTECODE",
                "PYTHONNOUSERSITE",
                "SystemRoot",
                "TEMP",
                "TMP",
                "TMPDIR",
                "USERPROFILE",
                "XDG_CACHE_HOME",
                "XDG_CONFIG_HOME",
                "XDG_DATA_HOME",
            ]
        );
        // `SystemRoot` inconnu : le dossier habituel.
        let env = text(&environment(
            &runtime,
            &dirs,
            &System::default(),
            None,
            true,
        ));
        assert_eq!(env["SystemRoot"], r"C:\Windows");
    }

    /// Rien de ce qui ouvrirait le réseau ou des traces n'est jamais posé,
    /// sur aucun système ; tout chemin d'écriture reste sous les données.
    #[test]
    fn no_forbidden_variable_and_no_path_outside_the_data() {
        let dirs = dirs();
        let runtime = runtime(&dirs.root);
        for windows in [false, true] {
            let env = portable(&environment(
                &runtime,
                &dirs,
                &System::default(),
                Some("k"),
                windows,
            ));
            for name in env.keys() {
                assert!(!FORBIDDEN.iter().any(|bad| name.starts_with(bad)), "{name}");
            }
            for name in [
                "HOME",
                "TMPDIR",
                "XDG_CACHE_HOME",
                "XDG_CONFIG_HOME",
                "XDG_DATA_HOME",
                "COLI_SETUP_HOME",
            ] {
                assert!(env[name].starts_with("/d/engine/colibri/run/"), "{name}");
            }
            assert!(env["COLI_EVENT_LOG"].starts_with("/d/logs/"));
        }
    }

    #[test]
    fn serve_arguments_are_the_proven_ones() {
        let root = PathBuf::from("/d/engine/colibri");
        let runtime = runtime(&root);
        let import = root.join("models/m");
        let args = |cpu| -> Vec<String> {
            serve_args(&runtime, &import, 18433, 4096, cpu)
                .iter()
                .map(|arg| slashes(&arg.to_string_lossy()))
                .collect()
        };
        assert_eq!(
            args(false),
            [
                "-B",
                "-E",
                "-s",
                "/d/engine/colibri/2.5.0/terminal/app/coli",
                "serve",
                "--model",
                "/d/engine/colibri/models/m",
                "--host",
                "127.0.0.1",
                "--port",
                "18433",
                "--ctx",
                "4096",
                "--auto-tier",
                "--gpu",
                "auto",
            ]
        );
        let cpu = args(true);
        assert_eq!(cpu[cpu.len() - 2..], ["--gpu", "none"]);
        assert_eq!(cpu[..cpu.len() - 1], args(false)[..cpu.len() - 1]);
        // Ni clé, ni sous-commande interdite.
        for arg in args(false) {
            assert!(!FORBIDDEN_COMMANDS.contains(&arg.as_str()), "{arg}");
            assert!(!arg.contains("api-key"), "{arg}");
        }
    }

    #[test]
    fn import_arguments_call_the_tool_without_projector() {
        let root = PathBuf::from("/d/engine/colibri");
        let runtime = runtime(&root);
        let args: Vec<String> = import_args(
            &runtime,
            Path::new("/models/a b/m.gguf"),
            &root.join("models/m"),
        )
        .iter()
        .map(|arg| slashes(&arg.to_string_lossy()))
        .collect();
        assert_eq!(
            args,
            [
                "-B",
                "-E",
                "-s",
                "/d/engine/colibri/2.5.0/terminal/app/tools/gguf_import.py",
                "/models/a b/m.gguf",
                "/d/engine/colibri/models/m",
                "--mode",
                "link",
                "--no-mtp",
                "--no-mmproj",
            ]
        );
    }

    #[test]
    fn the_stop_file_and_the_log_are_named_like_colibri_and_llama() {
        assert_eq!(
            stop_file(Path::new("/d/run/tmp"), 18433),
            PathBuf::from("/d/run/tmp/coli-serve-18433.stop")
        );
        assert_eq!(log_name("a/b:Q4_K_M"), "colibri-a_b_Q4_K_M.log");
    }

    #[test]
    fn the_tail_keeps_the_last_lines_without_the_probes() {
        let log = "first\n\n[api] 127.0.0.1 - \"GET /health HTTP/1.1\" 200 -\nsecond\nthird\nfourth\nfifth\n[api] 127.0.0.1 - \"GET /health HTTP/1.1\" 200 -\n";
        assert_eq!(tail(log), "second | third | fourth | fifth");
        assert_eq!(tail(""), "");
        let long = "x".repeat(2000);
        let cut = tail(&long);
        assert_eq!(cut.chars().count(), TAIL_CHARS + 1);
        assert!(cut.starts_with('…'));
    }

    /// La commande : l'interpréteur du pack, environnement vidé, dossier
    /// d'exécution, et pas la clé sur la ligne de commande.
    #[test]
    fn the_command_inherits_nothing() {
        let dir = crate::engine::tests::temp_dir();
        let settings = Settings::new(dir.path());
        let dirs = settings.dirs(&dir.path().join("logs"));
        let runtime = runtime(&dirs.root);
        let env = environment(&runtime, &dirs, &System::default(), Some("s3cret"), false);
        let command = command(
            &settings,
            &runtime,
            &dirs,
            serve_args(&runtime, &dirs.models().join("m"), 1234, 2048, true),
            env.clone(),
        );
        assert_eq!(command.get_program(), runtime.python.as_os_str());
        assert_eq!(command.get_current_dir(), Some(dirs.run().as_path()));
        assert!(dirs.run().starts_with(dir.path()));
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(!args.iter().any(|arg| arg.contains("s3cret")));
        assert_eq!(args[..3], ["-B", "-E", "-s"]);
        // Chaque variable de la commande est posée explicitement (aucune
        // « retirée », aucune héritée : `env_clear`), et ce sont exactement
        // celles de `environment`.
        let set: BTreeMap<OsString, OsString> = command
            .get_envs()
            .map(|(key, value)| (key.to_owned(), value.expect("jamais retirée").to_owned()))
            .collect();
        assert_eq!(set, env);
    }
}
