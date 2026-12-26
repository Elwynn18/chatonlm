//! Branchement de l'Atelier sur l'app : modèle choisi et ouvert par le
//! moteur (`agent::Worker`, relâché à la fin du lancement : pause,
//! annulation, fermeture), pipeline mené contre l'hôte réel, notifications
//! outils réels du projet ([`super::tools`]) et collecte des sources menée
//! AVANT l'ouverture du modèle ([`run_project`]), notifications
//! du bureau (textes par `t!`), avis vers la page (`workshop-event`),
//! dossier des projets par défaut (`Documents/ChatonLM`, Linux et Windows,
//! résolu par Tauri).

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use tauri::{AppHandle, Emitter, Manager};

use super::model::{self, ChoiceError, ModelChoice};
use super::pipeline::host::Host;
use super::pipeline::tools::Tools;
use super::pipeline::{Model, RunEnd};
use super::project::ProjectHost;
use super::service::{self, Alert, Deps, Outcome, Runner, Workshop};
use super::tools::{Card, MediaSource, ProjectTools, Reader, Speech};
use super::{NOTICE_EVENT, WorkshopNotice};
use crate::agent::{Worker, WorkerOptions};
use crate::i18n::t;
use crate::llm::Access;
use crate::store::Store;
use crate::transcription::Transcription;

/// Nom du dossier des projets sous le dossier Documents.
const PROJECTS_DIR: &str = "ChatonLM";

/// Ce qu'un projet lancé fait dans l'app.
struct AppRunner {
    access: Access,
    app: AppHandle,
}

impl AppRunner {
    /// Outils réels du projet : recherche web de l'app, pages publiques,
    /// outil Transcription, prêt de la carte pour un modèle local.
    fn tools(&self, host: Arc<ProjectHost>, model: &str) -> ProjectTools {
        let speech = self.app.try_state::<Transcription>().map(|transcription| {
            let (app, store) = (self.app.clone(), self.access.store().clone());
            Speech {
                transcription: transcription.inner().clone(),
                store: self.access.store().clone(),
                prepare: Arc::new(move |source| {
                    let (app, store) = (app.clone(), store.clone());
                    Box::pin(async move {
                        match source {
                            MediaSource::File(path) => {
                                crate::transcription::prepare_file(&app, &store, &path).await
                            }
                            MediaSource::Url(url) => {
                                crate::transcription::prepare_url(&app, &store, &url).await
                            }
                        }
                    })
                }),
            }
        });
        // Un modèle distant n'occupe pas la carte : rien à prêter.
        let card = self
            .app
            .try_state::<crate::resources::Resources>()
            .filter(|_| !crate::llm::ids::is_remote(model))
            .map(|resources| Card {
                resources: resources.inner().clone(),
                engine: Arc::new(self.access.engine().clone()),
                model: model.to_owned(),
            });
        ProjectTools::new(
            host,
            self.access.web_search().clone(),
            Reader::Public,
            speech,
            card,
        )
    }
}

impl Runner for AppRunner {
    fn choose(&self, requested: String) -> BoxFuture<'static, Result<ModelChoice, ChoiceError>> {
        let access = self.access.clone();
        Box::pin(async move { model::choose(&access, &requested).await })
    }

    fn run(&self, host: Arc<ProjectHost>, choice: ModelChoice) -> BoxFuture<'static, Outcome> {
        let access = self.access.clone();
        let tools = self.tools(host.clone(), &choice.id);
        Box::pin(async move {
            let open = || async {
                let opened = Worker::open(
                    &access,
                    &choice.id,
                    WorkerOptions {
                        ctx_min: choice.ctx,
                        cancel: host.cancelled(),
                    },
                )
                .await;
                match opened {
                    Ok(worker) => {
                        // Le projet tient son modèle : plus de prêt de la carte.
                        tools.model_opened();
                        Ok(worker)
                    }
                    Err(crate::agent::AgentError::Cancelled) => Err(Outcome::Cancelled),
                    Err(error) => Err(Outcome::Failed(error.code().to_owned())),
                }
            };
            run_project(&*host, &tools, open).await
        })
    }
}

/// Déroulement d'un projet lancé : la collecte des sources d'abord, SANS
/// modèle de texte (`pipeline::collect` : la carte est libre pour la
/// transcription), puis le modèle est ouvert (`open`) et le pipeline mené
/// avec lui. Un projet arrêté pendant la collecte (pause, annulation,
/// fermeture : `collect` rend alors sa fin) n'ouvre pas le modèle. Le modèle
/// est relâché à la fin (session rendue : il redevient évinçable).
pub(crate) async fn run_project<M, F>(
    host: &dyn Host,
    tools: &dyn Tools,
    open: impl FnOnce() -> F,
) -> Outcome
where
    M: Model,
    F: Future<Output = Result<M, Outcome>>,
{
    if let Some(end) = super::pipeline::collect(host, tools).await {
        return outcome(end);
    }
    let model = match open().await {
        Ok(model) => model,
        Err(outcome) => return outcome,
    };
    let end = super::pipeline::run(host, &model, tools).await;
    drop(model);
    outcome(end)
}

/// Fin du pipeline, vue du socle.
fn outcome(end: RunEnd) -> Outcome {
    match end {
        RunEnd::Delivered { .. } => Outcome::Delivered,
        RunEnd::Cancelled => Outcome::Cancelled,
        RunEnd::Rejected => Outcome::Rejected,
        RunEnd::Failed { code } => Outcome::Failed(code),
    }
}

/// Notification du bureau d'une alerte de l'Atelier.
fn texts(alert: &Alert) -> (String, String) {
    match alert {
        Alert::Waiting { title } => (
            t!("workshop.notify.waitingTitle"),
            t!("workshop.notify.waitingBody", title = title),
        ),
        Alert::Done { title } => (
            t!("workshop.notify.doneTitle"),
            t!("workshop.notify.doneBody", title = title),
        ),
        Alert::Failed { title } => (
            t!("workshop.notify.failedTitle"),
            t!("workshop.notify.failedBody", title = title),
        ),
        Alert::Paused { count } => (
            t!("workshop.notify.pausedTitle"),
            t!("workshop.notify.pausedBody", count = count),
        ),
    }
}

/// Dossier des projets par défaut : `<Documents>/ChatonLM` (dossier
/// Documents du bureau sous Linux, dossier connu « Documents » sous
/// Windows ; à défaut, `Documents` du dossier personnel).
fn default_root(app: &AppHandle) -> Option<PathBuf> {
    let path = app.path();
    path.document_dir()
        .ok()
        .or_else(|| path.home_dir().ok().map(|home| home.join("Documents")))
        .map(|documents| documents.join(PROJECTS_DIR))
}

/// Ce que fait un projet lancé : le pipeline avec un vrai modèle ; essais de
/// l'app réelle avec `CHATONLM_E2E_WORKSHOP` : un déroulé écrit, sans modèle
/// ([`super::scripted`]).
fn runner(app: &AppHandle, access: Access) -> Arc<dyn Runner> {
    #[cfg(feature = "e2e")]
    if let Some(path) = std::env::var_os(super::scripted::SCRIPT_ENV) {
        return Arc::new(super::scripted::ScriptRunner::new(path.into()));
    }
    Arc::new(AppRunner {
        access,
        app: app.clone(),
    })
}

/// Pose l'Atelier une fois la base ouverte et l'accès aux modèles posé
/// (démarrage, ou base récupérée ; une seule fois) : projets interrompus mis
/// en pause, notification s'il y en a.
pub(crate) fn setup(app: &AppHandle) {
    if app.try_state::<Workshop>().is_some() {
        return;
    }
    let (Some(store), Some(access)) = (app.try_state::<Store>(), app.try_state::<Access>()) else {
        return;
    };
    let (store, access) = (store.inner().clone(), access.inner().clone());
    let alerting = app.clone();
    let noticing = app.clone();
    let workshop = Workshop::new(
        store,
        Deps {
            runner: runner(app, access),
            alert: Arc::new(move |alert| {
                let app = alerting.clone();
                service::spawn(async move {
                    let (title, body) = texts(&alert);
                    crate::desktop::notify::notify(&app, &title, &body).await;
                });
            }),
            notice: Arc::new(move |notice: WorkshopNotice| {
                let _ = noticing.emit(NOTICE_EVENT, notice);
            }),
            interactive: app.state::<crate::resources::Interactive>().inner().clone(),
            grace: service::GRACE,
            notice_interval: service::NOTICE_INTERVAL,
            default_root: default_root(app),
            park_after: service::PARK_AFTER,
            // Fichiers audio ou vidéo : seulement ceux que le sélecteur ou un
            // dépôt natif a remis à la page (`Transcription::grant`).
            media_granted: {
                let app = app.clone();
                Arc::new(move |path| {
                    app.try_state::<Transcription>()
                        .is_some_and(|transcription| transcription.is_granted(path))
                })
            },
        },
    );
    workshop.recover();
    app.manage(workshop);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_alert_has_a_title_and_a_body() {
        for alert in [
            Alert::Waiting {
                title: "Guide".into(),
            },
            Alert::Done {
                title: "Guide".into(),
            },
            Alert::Failed {
                title: "Guide".into(),
            },
            Alert::Paused { count: 2 },
        ] {
            let (title, body) = texts(&alert);
            assert!(!title.contains("workshop."), "{title}");
            assert!(!body.contains("workshop."), "{body}");
            assert!(!body.contains('{'), "{body}");
        }
    }
}
