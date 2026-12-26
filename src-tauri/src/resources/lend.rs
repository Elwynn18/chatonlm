//! Prêt de la carte graphique (propre à ChatonLM, Atelier ; conception
//! `109-moteur-taches-conception.md` § 6) : un travail de fond qui tient un
//! modèle de texte le décharge le temps d'un travail qui veut la carte
//! entière (lot d'images, transcription), puis le rouvre.
//!
//! Le prêt ne rouvre pas le modèle : l'appelant a déjà rendu sa session
//! (un modèle tenu ne serait jamais évincé), et la rouvre ensuite par le
//! chemin ordinaire (lot 0 : environ 15 s à chaud, 38 s à froid). Seul un
//! modèle LIBRE est déchargé ([`crate::engine::Engine::unload_idle`]) : tenu
//! par un autre travail (réponse d'une conversation, cours de l'Étude,
//! synthèse d'une transcription), il reste chargé, et le travail se fait
//! sans prêt (relecture 114 : le prêt coupait net une génération en cours).
//! La VRAM rendue (seulement si une
//! instance a vraiment été arrêtée) est signalée au moteur
//! ([`crate::engine::Engine::gpu_freed`]) pour que les modèles repliés sur le
//! processeur réessaient la carte à leur prochain chargement. Code commun à
//! Linux et Windows.

use std::future::Future;
use std::time::Duration;

use futures_util::future::BoxFuture;
use tokio::time::Instant;

use super::Resources;

/// Durées d'un prêt (vue d'avancement, journal).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LendReport {
    /// Le modèle de texte était chargé : il a été arrêté pour le travail.
    pub unloaded: bool,
    /// Déchargement du modèle de texte (0 sans modèle à décharger).
    pub unload_ms: u64,
    /// Travail fait avec la carte.
    pub job_ms: u64,
}

/// Ce que le prêt demande au moteur de texte (le vrai moteur, ou un faux
/// dans les essais).
pub(crate) trait TextEngine: Send + Sync {
    /// Arrête le modèle `id` s'il est chargé et libre, et attend la fin de
    /// son processus ; `false` : rien d'arrêté (il n'était pas chargé, ou un
    /// travail le tient : il n'est alors jamais touché).
    fn unload<'a>(&'a self, id: &'a str) -> BoxFuture<'a, bool>;
    /// VRAM rendue (quantité inconnue).
    fn gpu_freed(&self);
}

impl TextEngine for crate::engine::Engine {
    fn unload<'a>(&'a self, id: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(self.unload_idle(id))
    }

    fn gpu_freed(&self) {
        crate::engine::Engine::gpu_freed(self, None);
    }
}

impl Resources {
    /// Prête la carte à `job` : décharge `text_model` (s'il est donné ; sans
    /// effet s'il n'est pas chargé, ou si un travail le tient), signale la
    /// VRAM rendue (s'il a été arrêté),
    /// lance `job` (qui apprend si un modèle a vraiment été arrêté : la
    /// carte lui est alors « prêtée »), attend sa fin, rend son résultat et
    /// les durées. L'appelant a rendu sa session avant, et rouvre le modèle
    /// de texte après. `engine` : le moteur de texte de l'app (un faux dans
    /// les essais).
    ///
    /// L'appelant (l'Atelier) attend d'abord que l'utilisateur ne se serve
    /// plus de l'app ([`super::interactive::Interactive::idle`]) : un modèle
    /// au repos qu'il allait reprendre serait rechargé à froid. Un modèle
    /// dont une requête est en cours n'est de toute façon jamais arrêté.
    pub async fn lend_gpu<T, F: Future<Output = T>>(
        &self,
        engine: &(impl TextEngine + ?Sized),
        text_model: Option<&str>,
        job: impl FnOnce(bool) -> F,
    ) -> (T, LendReport) {
        lend(engine, text_model, job).await
    }
}

/// Travail de [`Resources::lend_gpu`], sur tout moteur de texte.
pub(crate) async fn lend<T, F: Future<Output = T>>(
    engine: &(impl TextEngine + ?Sized),
    text_model: Option<&str>,
    job: impl FnOnce(bool) -> F,
) -> (T, LendReport) {
    let started = Instant::now();
    let mut stopped = false;
    if let Some(model) = text_model
        && engine.unload(model).await
    {
        stopped = true;
        engine.gpu_freed();
        // i18n-ignore : journal.
        crate::app_log!("chatonlm: text model {model} unloaded to lend the graphics card");
    }
    let unloaded = Instant::now();
    let value = job(stopped).await;
    let report = LendReport {
        unloaded: stopped,
        unload_ms: millis(unloaded - started),
        job_ms: millis(unloaded.elapsed()),
    };
    (value, report)
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use parking_lot::Mutex;

    use super::*;

    /// Faux moteur : journal des appels, déchargement de 2 s (sauf
    /// `absent` : modèle pas chargé, rien d'arrêté).
    #[derive(Default)]
    struct Fake {
        log: Arc<Mutex<Vec<String>>>,
        absent: bool,
    }

    impl TextEngine for Fake {
        fn unload<'a>(&'a self, id: &'a str) -> BoxFuture<'a, bool> {
            Box::pin(async move {
                self.log.lock().push(format!("unload {id} start"));
                if self.absent {
                    return false;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                self.log.lock().push(format!("unload {id} end"));
                true
            })
        }

        fn gpu_freed(&self) {
            self.log.lock().push("gpu freed".into());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_text_model_is_unloaded_before_the_job_and_times_are_reported() {
        let engine = Fake::default();
        let log = engine.log.clone();
        let job = |unloaded: bool| async move {
            log.lock().push(format!("job start, unloaded: {unloaded}"));
            tokio::time::sleep(Duration::from_secs(3)).await;
            log.lock().push("job end".into());
            42
        };
        let (value, report) = lend(&engine, Some("qwen3-8b"), job).await;
        assert_eq!(value, 42);
        assert_eq!(
            *engine.log.lock(),
            [
                "unload qwen3-8b start",
                "unload qwen3-8b end",
                "gpu freed",
                "job start, unloaded: true",
                "job end",
            ]
        );
        assert_eq!(
            report,
            LendReport {
                unloaded: true,
                unload_ms: 2_000,
                job_ms: 3_000,
            }
        );
    }

    /// Avec le vrai moteur (faux llama-server) : le modèle de texte est
    /// arrêté, processus fini, avant que le travail ne commence.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_engine_lets_go_of_the_model_for_the_job() {
        let bench = crate::engine::tests::bench();
        let id = bench.install("simple", 1 << 30);
        bench
            .engine
            .preload(&id, crate::engine::LoadOptions::default())
            .await
            .unwrap();
        let pid = bench.engine.pid_of(&id).expect("model running");
        let engine = bench.engine.clone();
        let (seen, _) = Resources::new()
            .lend_gpu(&bench.engine, Some(&id), |_| async move {
                (engine.running().len(), crate::engine::tests::alive(pid))
            })
            .await;
        assert_eq!(seen, (0, false), "the model still runs during the job");
        bench.engine.shutdown().await;
    }

    /// Modèle nommé mais pas chargé : rien d'arrêté, aucune VRAM signalée
    /// (les modèles repliés sur le processeur ne réessaient pas la carte
    /// pour rien).
    #[tokio::test(start_paused = true)]
    async fn an_unloaded_text_model_frees_nothing() {
        let engine = Fake {
            absent: true,
            ..Fake::default()
        };
        let (value, report) = lend(&engine, Some("qwen3-8b"), |unloaded| async move {
            assert!(!unloaded);
            7
        })
        .await;
        assert_eq!(value, 7);
        assert!(!report.unloaded);
        assert_eq!(*engine.log.lock(), ["unload qwen3-8b start"]);
    }

    /// Avec le vrai moteur : un modèle qui n'est pas chargé n'est pas
    /// déchargé ; un modèle chargé l'est.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_engine_tells_whether_a_model_was_unloaded() {
        let bench = crate::engine::tests::bench();
        let id = bench.install("simple", 1 << 30);
        assert!(!TextEngine::unload(&bench.engine, &id).await);
        bench
            .engine
            .preload(&id, crate::engine::LoadOptions::default())
            .await
            .unwrap();
        assert!(TextEngine::unload(&bench.engine, &id).await);
        assert!(bench.engine.running().is_empty());
        bench.engine.shutdown().await;
    }

    /// Avec le vrai moteur : un modèle TENU par un autre travail (un `Lease`
    /// vivant : conversation, Étude, synthèse) n'est pas arrêté ; le travail
    /// se fait sans prêt, et le `Lease` reste utilisable. Rendu, le modèle
    /// se prête.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_model_held_by_another_job_is_never_unloaded() {
        let bench = crate::engine::tests::bench();
        let id = bench.install("simple", 1 << 30);
        let lease = bench
            .engine
            .ensure(&id, crate::engine::LoadOptions::default())
            .await
            .unwrap();
        let pid = bench.engine.pid_of(&id).expect("model running");
        let engine = bench.engine.clone();
        let (seen, report) = Resources::new()
            .lend_gpu(&bench.engine, Some(&id), |unloaded| async move {
                (
                    unloaded,
                    engine.running().len(),
                    crate::engine::tests::alive(pid),
                )
            })
            .await;
        assert_eq!(seen, (false, 1, true), "a held model was stopped");
        assert!(!report.unloaded);
        assert!(!lease.unloaded());
        drop(lease);
        let (unloaded, report) = Resources::new()
            .lend_gpu(&bench.engine, Some(&id), |unloaded| async move { unloaded })
            .await;
        assert!(unloaded && report.unloaded);
        assert!(bench.engine.running().is_empty());
        bench.engine.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn without_a_text_model_only_the_job_runs() {
        let engine = Fake::default();
        let (value, report) = lend(&engine, None, |_| async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            "done"
        })
        .await;
        assert_eq!(value, "done");
        assert!(engine.log.lock().is_empty());
        assert_eq!(
            report,
            LendReport {
                unloaded: false,
                unload_ms: 0,
                job_ms: 500,
            }
        );
    }
}
