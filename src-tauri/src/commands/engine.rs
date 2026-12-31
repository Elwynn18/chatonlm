//! Écran du moteur de texte (lot L5b) : état de `llama-server` livré
//! (version, accélération, repli sur le processeur) et journal des modèles ;
//! pack CUDA facultatif (`engine::cuda`) : état, téléchargement après la
//! licence de NVIDIA, annulation, réglage, retrait ; pack Colibrì facultatif
//! (`engine::colibri`, modèles plus gros que la mémoire) : état,
//! téléchargement après l'accord, annulation, réglage, retrait.

use serde::Serialize;
use tauri::{AppHandle, State};
use ts_rs::TS;

use crate::engine::colibri::{Colibri, ColibriPhase, ColibriStatus};
use crate::engine::cuda::{Cuda, CudaStatus};
use crate::engine::{ColibriFailure, Engine};
use crate::error::AppResult;
use crate::hub::hardware::Machine;

/// Accélération du moteur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum EngineBackend {
    /// Carte NVIDIA par le pack CUDA.
    Cuda,
    /// Carte graphique (Vulkan).
    Vulkan,
    /// Processeur : aucune carte vue, ou repli de la session.
    Cpu,
}

/// État du moteur (écran du moteur).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EngineStatus {
    /// Le binaire `llama-server` est livré.
    pub available: bool,
    /// Version construite (`VERSION` à côté du binaire).
    pub version: Option<String>,
    pub backend: EngineBackend,
    /// Première carte vue.
    pub gpu_name: Option<String>,
    /// La carte a échoué pendant cette session : modèles sur le processeur.
    pub cpu_fallback: bool,
    /// Dossier des journaux (`llama-*.log`).
    pub logs_dir: String,
}

/// État d'après les faits lus (règle pure) : processeur sans carte vue
/// (aucune, ou machine illisible) ou après un repli ; CUDA quand le pack
/// sert les prochains chargements (`cuda` : sa carte).
pub fn status_of(
    available: bool,
    version: Option<String>,
    machine: Option<&Machine>,
    cpu_fallback: bool,
    logs_dir: String,
    cuda: Option<String>,
) -> EngineStatus {
    let gpu_name = machine
        .and_then(|machine| machine.gpus.first())
        .map(|gpu| gpu.name.clone());
    let (backend, gpu_name) = match cuda {
        _ if cpu_fallback => (EngineBackend::Cpu, gpu_name),
        Some(card) => (EngineBackend::Cuda, Some(card)),
        None if gpu_name.is_none() => (EngineBackend::Cpu, gpu_name),
        None => (EngineBackend::Vulkan, gpu_name),
    };
    EngineStatus {
        available,
        version,
        backend,
        gpu_name,
        cpu_fallback,
        logs_dir,
    }
}

/// État du moteur lu maintenant (écran du moteur, diagnostic d'un
/// signalement).
pub(crate) async fn current(engine: &Engine) -> EngineStatus {
    let version = engine
        .binary()
        .as_deref()
        .and_then(crate::engine::binary::version);
    let machine = engine.machine().await;
    let cuda = match engine.cuda().select().await {
        Some(_) => engine
            .cuda()
            .assessment(false)
            .await
            .shown
            .map(|gpu| gpu.name),
        None => None,
    };
    status_of(
        engine.available(),
        version,
        machine.as_ref(),
        engine.gpu_failed(),
        engine.logs_dir().to_string_lossy().into_owned(),
        cuda,
    )
}

#[tauri::command]
pub async fn engine_status(engine: State<'_, Engine>) -> AppResult<EngineStatus> {
    Ok(current(&engine).await)
}

/// Vue des ressources (Réglages › Modèles, près de la jauge de la VRAM) :
/// où sont Whisper et le moteur d'images (les modèles de texte sont dans la
/// liste du moteur).
#[tauri::command]
pub async fn resources_view(
    resources: State<'_, crate::resources::Resources>,
) -> AppResult<crate::resources::ResourcesView> {
    Ok(resources.view().await)
}

/// État du pack CUDA ; `fresh` : cartes NVIDIA détectées de nouveau.
#[tauri::command]
pub async fn cuda_status(cuda: State<'_, Cuda>, fresh: bool) -> AppResult<CudaStatus> {
    Ok(cuda.status(fresh).await)
}

/// Télécharge et installe le pack ; refusé sans la licence de NVIDIA
/// acceptée (`accept_license`), ou sur une machine incompatible.
#[tauri::command]
pub async fn cuda_install(cuda: State<'_, Cuda>, accept_license: bool) -> AppResult<()> {
    cuda.install(accept_license).await
}

/// Arrête le téléchargement ou l'installation du pack.
#[tauri::command]
pub async fn cuda_cancel(cuda: State<'_, Cuda>) -> AppResult<()> {
    cuda.cancel();
    Ok(())
}

/// Réglage « Accélération NVIDIA » (prochains chargements).
#[tauri::command]
pub async fn cuda_set_enabled(cuda: State<'_, Cuda>, enabled: bool) -> AppResult<()> {
    cuda.set_enabled(enabled)
}

/// Retire le pack ; le moteur est gelé et ses modèles déchargés (ses
/// bibliothèques peuvent être ouvertes par leurs processus) : aucun
/// lancement ne commence pendant le retrait, une demande attend sa fin.
#[tauri::command]
pub async fn cuda_remove(engine: State<'_, Engine>, cuda: State<'_, Cuda>) -> AppResult<()> {
    let _frozen = engine.freeze().await;
    cuda.remove().await
}

/// État du pack Colibrì.
#[tauri::command]
pub async fn colibri_status(colibri: State<'_, Colibri>) -> AppResult<ColibriStatus> {
    Ok(colibri.status())
}

/// Échecs de Colibrì de cette session : modèles qu'il n'a pas pu lancer,
/// servis par `llama-server` depuis (raison technique montrée telle quelle
/// dans Réglages › Moteur). La page les relit à chaque changement de la
/// liste des modèles du moteur (événement `engine-models`, émis au repli) et
/// de l'état du pack (réactivé ou retiré : la liste est vidée).
#[tauri::command]
pub async fn colibri_failures(engine: State<'_, Engine>) -> AppResult<Vec<ColibriFailure>> {
    Ok(engine.colibri_failures())
}

/// Télécharge et installe le pack Colibrì ; refusé sans l'accord de
/// l'utilisateur (`accept` : logiciel tiers, binaires non signés), ou sur un
/// système sans pack. La suite (progression, échec par code) vient par
/// l'événement `engine-colibri`.
#[tauri::command]
pub async fn colibri_install(
    engine: State<'_, Engine>,
    colibri: State<'_, Colibri>,
    accept: bool,
) -> AppResult<()> {
    install_colibri(&engine, &colibri, accept).await
}

/// Voir [`colibri_install`]. Une installation qui va commencer (accord
/// donné, rien en cours) décharge d'abord le modèle que Colibrì sert, comme
/// le retrait : le dossier du pack est remplacé à la fin (sous Windows, un
/// fichier ouvert ne se remplace pas, et le serveur lancé depuis l'ancien
/// dossier ne doit pas lui survivre). Les modèles de `llama-server` ne sont
/// pas touchés. Un second appel pendant le téléchargement ne décharge rien.
pub(crate) async fn install_colibri(
    engine: &Engine,
    colibri: &Colibri,
    accept: bool,
) -> AppResult<()> {
    let idle = matches!(
        colibri.status().phase,
        ColibriPhase::Absent | ColibriPhase::Installed
    );
    if accept && idle {
        engine.unload_colibri().await;
    }
    colibri.install(accept).await
}

/// Arrête le téléchargement ou l'installation du pack Colibrì.
#[tauri::command]
pub async fn colibri_cancel(colibri: State<'_, Colibri>) -> AppResult<()> {
    colibri.cancel();
    Ok(())
}

/// Réglage « Utiliser Colibrì ». Coupé : le pack n'est plus donné à un
/// lancement (`Pack::runtime`), PUIS le modèle que Colibrì sert est
/// déchargé (attendu fini) : la demande suivante le relance par
/// `llama-server`. Remis : les échecs de Colibrì de la session sont
/// oubliés.
#[tauri::command]
pub async fn colibri_set_enabled(
    engine: State<'_, Engine>,
    colibri: State<'_, Colibri>,
    enabled: bool,
) -> AppResult<()> {
    colibri.set_enabled(enabled)?;
    if enabled {
        engine.colibri_reset();
    } else {
        engine.unload_colibri().await;
    }
    Ok(())
}

/// Retire le pack Colibrì. Dans l'ordre : le pack n'est plus donné à un
/// lancement (`Pack::runtime` vide dès le début du retrait), le modèle que
/// Colibrì sert est déchargé et son processus attendu fini (sous Windows,
/// ses fichiers sont alors libres), puis tout `<données>/engine/colibri`
/// est effacé : le pack, mais aussi le dossier d'exécution (`run/`) et les
/// modèles importés (`models/`), qui se refont. Les modèles de
/// `llama-server` ne sont pas touchés (au contraire de `cuda_remove`, qui
/// gèle tout le moteur : ses bibliothèques sont chargées par chaque
/// processus). Un lancement par Colibrì commencé juste avant échoue ou se
/// replie sur `llama-server`. L'état passe à « retrait » dès le début
/// (avant le déchargement, qui peut durer), et une seconde demande pendant
/// la première (double clic) ne lance pas un second retrait : elle attend
/// la fin du premier.
#[tauri::command]
pub async fn colibri_remove(
    engine: State<'_, Engine>,
    colibri: State<'_, Colibri>,
) -> AppResult<()> {
    remove_colibri(&engine, &colibri).await
}

/// Voir [`colibri_remove`].
pub(crate) async fn remove_colibri(engine: &Engine, colibri: &Colibri) -> AppResult<()> {
    let Some(removal) = colibri.begin_removal() else {
        colibri.removal_done().await;
        return Ok(());
    };
    engine.unload_colibri().await;
    let removed = colibri.finish_removal(removal).await;
    engine.colibri_reset();
    removed
}

/// Ouvre le dossier des journaux du moteur (`<données>/logs`).
#[tauri::command]
pub async fn open_engine_logs(app: AppHandle) -> AppResult<()> {
    let dir = crate::paths::data_dir(&app)?.join("logs");
    std::fs::create_dir_all(&dir)?;
    super::system::open_path(&dir).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::types::HubGpu;

    fn machine(gpus: &[&str]) -> Machine {
        Machine {
            gpus: gpus
                .iter()
                .map(|name| HubGpu {
                    name: (*name).into(),
                    vram_total: 8 << 30,
                    vram_free: None,
                })
                .collect(),
            ram_total: 16 << 30,
            ram_available: 8 << 30,
        }
    }

    #[test]
    fn the_backend_follows_the_card_and_the_fallback() {
        let card = machine(&["RTX 3090", "iGPU"]);
        let status = status_of(
            true,
            Some("b12110".into()),
            Some(&card),
            false,
            "/l".into(),
            None,
        );
        assert_eq!(status.backend, EngineBackend::Vulkan);
        assert_eq!(status.gpu_name.as_deref(), Some("RTX 3090"));
        // Repli de la session : processeur, carte toujours nommée.
        let fallen = status_of(true, None, Some(&card), true, "/l".into(), None);
        assert_eq!(fallen.backend, EngineBackend::Cpu);
        assert!(fallen.cpu_fallback);
        // Aucune carte, ou machine illisible : processeur.
        assert_eq!(
            status_of(true, None, Some(&machine(&[])), false, "/l".into(), None).backend,
            EngineBackend::Cpu
        );
        assert_eq!(
            status_of(false, None, None, false, "/l".into(), None).backend,
            EngineBackend::Cpu
        );
        // Pack CUDA en service : sa carte NVIDIA (même si une autre est
        // vue en premier) ; un repli sur le processeur l'emporte.
        let cuda = status_of(
            true,
            None,
            Some(&machine(&["iGPU", "RTX 3090"])),
            false,
            "/l".into(),
            Some("NVIDIA GeForce RTX 3090".into()),
        );
        assert_eq!(cuda.backend, EngineBackend::Cuda);
        assert_eq!(cuda.gpu_name.as_deref(), Some("NVIDIA GeForce RTX 3090"));
        assert_eq!(
            status_of(true, None, Some(&card), true, "/l".into(), Some("x".into())).backend,
            EngineBackend::Cpu
        );
    }
}

/// Pack Colibrì et moteur ensemble (faux Colibrì : Unix).
#[cfg(all(test, unix))]
mod colibri_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::engine::ServedBy;
    use crate::engine::colibri::manager::Sources;
    use crate::engine::colibri::serve_tests::fake_settings;
    use crate::engine::tests::{Bench, alive, bench_with, dead, kept};

    const GIB: u64 = 1024 * 1024 * 1024;

    /// Moteur d'essai servi par le faux Colibrì, et le gestionnaire du même
    /// pack (aucun téléchargement : place libre nulle) ; états émis notés.
    fn bench() -> (Bench, Colibri, Arc<parking_lot::Mutex<Vec<ColibriStatus>>>) {
        let mut pack = None;
        let bench = bench_with(|config| {
            fake_settings(config, true);
            pack = Some(config.colibri.pack.clone());
        });
        let emitted = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let noted = emitted.clone();
        let colibri = Colibri::with_sources(
            pack.unwrap(),
            move |status| noted.lock().push(status.clone()),
            Sources {
                free_space: Some(0),
                ..Sources::default()
            },
        );
        (bench, colibri, emitted)
    }

    /// Installer (ou réinstaller) le pack décharge d'abord le modèle que
    /// Colibrì sert ; sans l'accord, rien n'est touché.
    #[tokio::test(flavor = "multi_thread")]
    async fn installing_the_pack_first_unloads_the_model_colibri_serves() {
        let (bench, colibri, _) = bench();
        let id = bench.install("simple", GIB);
        let llama = bench.install("other", GIB);
        bench.set_arch(&llama, "llama");
        let lease = bench.engine.ensure(&id, kept()).await.unwrap();
        assert_eq!(lease.served_by, ServedBy::Colibri);
        drop(lease);
        let pid = bench.engine.pid_of(&id).unwrap();
        // Sans accord : refusé, le modèle reste.
        assert!(
            install_colibri(&bench.engine, &colibri, false)
                .await
                .is_err()
        );
        assert!(alive(pid));
        assert_eq!(bench.engine.running().len(), 1);
        // Avec : le modèle servi par Colibrì part avant tout (l'installation
        // elle-même s'arrête ici faute de place : rien n'est téléchargé).
        install_colibri(&bench.engine, &colibri, true)
            .await
            .unwrap();
        assert!(dead(pid).await);
        assert!(bench.engine.running().is_empty());
        assert_eq!(
            colibri.status().error,
            Some(crate::engine::colibri::manager::ColibriError::Space)
        );
        bench.engine.shutdown().await;
    }

    /// Double clic sur « Remove » : l'état dit « retrait » dès le début
    /// (avant la fin du déchargement), la seconde demande ne lance pas un
    /// second retrait et ne finit qu'une fois le premier fini (le serveur
    /// arrêté, le dossier effacé).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_second_removal_waits_for_the_first() {
        let (bench, colibri, emitted) = bench();
        // Serveur sourd à l'arrêt poli : le déchargement dure (2 s).
        let id = bench.install("hang", GIB);
        drop(bench.engine.ensure(&id, kept()).await.unwrap());
        let pid = bench.engine.pid_of(&id).unwrap();
        let root = colibri.pack().root().to_path_buf();
        assert!(root.join("models").is_dir());
        let first = {
            let (engine, colibri) = (bench.engine.clone(), colibri.clone());
            tokio::spawn(async move { remove_colibri(&engine, &colibri).await })
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(alive(pid), "still unloading");
        assert_eq!(colibri.status().phase, ColibriPhase::Removing);
        assert!(colibri.pack().removing());
        // Seconde demande pendant la première.
        remove_colibri(&bench.engine, &colibri).await.unwrap();
        assert!(!alive(pid), "the second request waited for the unloading");
        assert!(!root.exists(), "and for the removal");
        assert!(!colibri.pack().removing());
        first.await.unwrap().unwrap();
        assert_eq!(colibri.status().phase, ColibriPhase::Absent);
        // Un seul retrait : l'état n'est entré qu'une fois en « retrait ».
        let phases: Vec<ColibriPhase> = emitted.lock().iter().map(|s| s.phase).collect();
        let entries = phases
            .iter()
            .zip(std::iter::once(&ColibriPhase::Absent).chain(phases.iter()))
            .filter(|(now, before)| {
                **now == ColibriPhase::Removing && **before != ColibriPhase::Removing
            })
            .count();
        assert_eq!(entries, 1, "{phases:?}");
        bench.engine.shutdown().await;
    }

    /// L'interrupteur basculé pendant un retrait est sans effet (sa marque
    /// serait écrite dans le dossier en cours d'effacement, et le pack
    /// resterait « coupé » après le retrait).
    #[tokio::test(flavor = "multi_thread")]
    async fn the_switch_does_nothing_during_a_removal() {
        let (bench, colibri, _) = bench();
        let removal = colibri.begin_removal().unwrap();
        assert!(colibri.begin_removal().is_none(), "one removal at a time");
        colibri.set_enabled(false).unwrap();
        drop(removal);
        assert!(colibri.pack().enabled());
        assert_eq!(colibri.status().phase, ColibriPhase::Absent);
        // Hors d'un retrait, il bascule.
        colibri.set_enabled(false).unwrap();
        assert!(!colibri.pack().enabled());
        bench.engine.shutdown().await;
    }
}
