//! ChatonLM : client desktop pour des modèles de langage locaux (moteur llama.cpp livré).

mod agent;
pub mod attachments;
mod bridge;
mod bug_report;
mod chat;
mod commands;
mod context_menu;
mod desktop;
mod dictation;
mod disk;
mod easy_link;
mod engine;
mod erase;
mod error;
mod gpu;
mod graphics;
mod http;
mod hub;
mod i18n;
mod image_gen;
mod image_models;
mod inference;
mod llm;
mod local_models;
mod logging;
mod os_util;
mod paths;
mod process;
mod proofread;
mod resources;
mod search;
mod shutdown;
mod startup;
mod store;
mod study;
mod tools;
mod transcription;
mod tts;
mod updater;
mod voice_mode;
mod window;
mod workshop;

use std::sync::Arc;
use std::time::Duration;

use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, RunEvent, WindowEvent};

use attachments::{Staging, protocol};
use chat::ChatEngine;
use dictation::Dictation;
use dictation::downloads::SpeechDownloads;
use hub::downloads::HubDownloads;
use startup::Startup;
use store::Store;

/// Temps laissé aux réponses en cours pour s'enregistrer, et aux
/// téléchargements du ModelHub pour fermer leur requête, à la fermeture.
const EXIT_GRACE: Duration = Duration::from_secs(1);

/// Processus enfant (extraction d'un PDF) : si l'app a été lancée pour cela,
/// fait le travail et renvoie le code de sortie, sans rien initialiser
/// d'autre ; sinon `None`. Appelé au tout début de `main`.
pub fn child_process() -> Option<i32> {
    attachments::pdf_child::run_if_requested()
}

/// Fermeture de l'app : réponses du chat, cours (rien noté en échec),
/// corrections (page et raccourci global) et projet de l'Atelier (en pause)
/// s'arrêtent.
fn stop_model_work(app: &tauri::AppHandle) {
    app.state::<ChatEngine>().cancel_all();
    app.state::<study::StudyEngine>().cancel_all();
    // Projet de l'Atelier en cours : arrêté, repris en pause au lancement.
    if let Some(workshop) = app.try_state::<workshop::Workshop>() {
        workshop.cancel_all();
    }
    app.state::<proofread::Proofreader>().cancel_all();
    app.state::<proofread::selection::Selection>().cancel();
}

/// Point d'entrée de l'application.
pub fn run() {
    graphics::apply_nvidia_workaround();
    // `APPIMAGE` et `APPDIR` hérités d'une autre AppImage par un paquet qui
    // n'en est pas une (.deb lancé depuis le terminal d'un éditeur livré en
    // AppImage) : retirés avant que Tauri ne les lise (relance, dossier des
    // ressources).
    updater::forget_foreign_appimage();

    let mut context = tauri::generate_context!();
    paths::apply_data_dir_override(&mut context);

    // Instance unique : relancer ChatonLM ramène la fenêtre existante au premier
    // plan (nom D-Bus dérivé de l'identifiant, distinct en développement) ;
    // `chatonlm --dictate` bascule la dictée, `chatonlm --proofread` corrige le
    // texte sélectionné, `chatonlm --read-aloud` le lit à voix haute, sans la
    // montrer.
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            desktop::on_second_instance(app, &args);
        }))
        // Sélecteurs natifs, ouverts seulement par les commandes pick_files et
        // pick_models_folder : la page n'a aucune permission `dialog:*`.
        .plugin(tauri_plugin_dialog::init())
        // Mises à jour (module updater) : seulement depuis le moteur, la
        // page n'a aucune permission `updater:*`.
        .plugin(tauri_plugin_updater::Builder::new().build());
    #[cfg(feature = "e2e")]
    let builder = builder.plugin(tauri_plugin_webdriver::init());
    // Raccourcis globaux de Windows (`RegisterHotKey`) : appelés du moteur
    // seulement (`desktop::shortcut`), la page n'a aucune permission
    // `global-shortcut:*`. Sous Linux, c'est le portail du bureau.
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());

    builder
        .setup(|app| {
            // Téléchargements du ModelHub : la liste complète part vers la
            // page à chaque changement (événement `hub-downloads`). Ils
            // survivent à un rechargement de la page.
            let handle = app.handle().clone();
            app.manage(HubDownloads::with_options(
                move |downloads| {
                    let _ = handle.emit(hub::DOWNLOADS_EVENT, downloads);
                },
                hub::downloads::Options::default(),
            ));
            #[cfg(debug_assertions)]
            // Permet aux essais de vérifier l'identifiant et le dossier de données.
            crate::app_log!(
                "chatonlm: identifier={} data={:?}",
                app.config().identifier,
                app.path().app_local_data_dir()
            );
            let data_dir = paths::data_dir(app.handle())?;
            // Journal de l'app et crochet de panique, avant tout le reste.
            logging::init(&data_dir.join("logs"));
            let database = data_dir.join("db").join("chatonlm.sqlite");
            // Une base illisible n'empêche pas la fenêtre de s'ouvrir : le
            // frontend montre le problème (voir startup.rs).
            let startup = Startup::new(database);
            let store = startup.open();
            // Base locale des modèles : les téléchargements du ModelHub y
            // écrivent (`<données>/models` par défaut).
            if let Some(store) = &store {
                app.state::<HubDownloads>()
                    .attach(store.clone(), data_dir.clone());
            }
            // Langue des textes du moteur (zone de notification, notifications,
            // erreurs) avant tout le reste.
            i18n::set_current(i18n::saved(store.as_ref()));
            #[cfg(any(debug_assertions, feature = "e2e"))]
            if let Some(store) = &store
                && std::env::var_os("CHATONLM_SEED_DEMO").is_some()
            {
                let now = store::now_ms();
                store.blocking(move |connection| {
                    store::chats::seed_demo_if_empty(connection, now)
                })?;
            }
            // Modèles des e2e (`CHATONLM_E2E_MODELS`), inscrits avant que la
            // page ou le moteur ne lisent la base.
            #[cfg(any(debug_assertions, feature = "e2e"))]
            if let Some(store) = &store {
                local_models::e2e_seed::apply(store, &data_dir)?;
            }
            // Moteur d'images (`sd-server`) : lancé à la première image,
            // arrêté après un temps sans image et à la fermeture.
            let sd_bin = image_gen::locate(app.path().resource_dir().ok().as_deref());
            app.manage(image_gen::ImageGen::new(image_gen::Config::new(
                sd_bin, &data_dir,
            )));
            // Moteur de texte (`llama-server`, un processus par modèle de la
            // base locale) : chaque changement part vers la page (événement
            // `engine-models`) et le chef de la carte graphique ; avant une
            // image, ses modèles inactifs rendent la VRAM.
            let text_engine = engine::Engine::new(
                engine::Config::new(engine::binary::llama_server_bin(app.handle()), &data_dir),
                Arc::new(engine::AppModels::new(store.clone(), data_dir.clone())),
            );
            let handle = app.handle().clone();
            text_engine.on_change(move |models| {
                let _ = handle.emit(engine::MODELS_EVENT, models);
                if let Some(gpu) = handle.try_state::<gpu::GpuChief>() {
                    gpu.poke();
                }
            });
            // Arbitre des ressources (choix du 20 nov. 2026) : texte, images
            // et Whisper se font de la place sur la carte graphique en
            // arrêtant ce qui est chargé sans servir ; Whisper passe sur la
            // carte (`whisper-server`) quand il y a la place.
            let resources = resources::Resources::new();
            let speech = app.state::<Dictation>().engine();
            resources.attach(
                text_engine.clone(),
                app.state::<image_gen::ImageGen>().inner().clone(),
                speech.clone(),
            );
            // Processeur imposé aux essais (`CHATONLM_LLAMA_CPU_ONLY`) : Whisper
            // aussi.
            if !engine::options::forced_cpu()
                && let Some(bin) = dictation::whisper_server::locate(
                    dictation::whisper_server::overridden().as_deref(),
                    app.path().resource_dir().ok().as_deref(),
                    dictation::whisper_server::dev_dir().as_deref(),
                )
            {
                let fallback = engine::binary::llama_server_bin(app.handle()).and_then(|bin| {
                    bin.parent()
                        .map(|dir| dir.join(engine::binary::FALLBACK_DIR))
                });
                speech.set_placement(Arc::new(dictation::whisper_server::Placement::new(
                    bin,
                    fallback,
                    resources::whisper_log(&text_engine.logs_dir()),
                    Arc::new(resources.clone()),
                )));
            }
            let releasing = text_engine.clone();
            let releasing_speech = resources.clone();
            app.state::<image_gen::ImageGen>()
                .before_image(Arc::new(move || {
                    let engine = releasing.clone();
                    let resources = releasing_speech.clone();
                    Box::pin(async move {
                        engine.release_idle().await;
                        resources.release_speech().await;
                    })
                }));
            app.manage(resources);
            // Priorité de l'utilisateur sur les travaux de fond (Atelier).
            let interactive = resources::Interactive::new();
            resources::interactive::install(interactive.clone());
            app.manage(interactive);
            app.state::<gpu::GpuChief>()
                .attach_engine(text_engine.clone());
            // Pack CUDA facultatif (écran du moteur) : état vers la page à
            // chaque changement (événement `engine-cuda`).
            let handle = app.handle().clone();
            app.manage(engine::cuda::Cuda::new(
                text_engine.cuda().clone(),
                env!("CARGO_PKG_VERSION"),
                move |status| {
                    let _ = handle.emit(engine::cuda::STATUS_EVENT, status);
                },
            ));
            // Pack Colibrì facultatif (modèles plus gros que la mémoire) :
            // état vers la page à chaque changement (événement
            // `engine-colibri`). Le même pack que celui du moteur de texte,
            // qui lance son serveur pour ces modèles.
            let handle = app.handle().clone();
            app.manage(engine::colibri::Colibri::new(
                text_engine.colibri().clone(),
                move |status| {
                    let _ = handle.emit(engine::colibri::STATUS_EVENT, status);
                },
            ));
            app.manage(text_engine);
            // Outils de la Transcription téléchargés à la demande (yt-dlp,
            // Deno) : état vers la page à chaque changement (événement
            // `tools-status`) ; anciennes versions effacées au lancement.
            let handle = app.handle().clone();
            app.manage(tools::Tools::new(
                paths::tools_dir(app.handle())?,
                move |status| {
                    let _ = handle.emit(tools::STATUS_EVENT, status);
                },
            ));
            // Transcription : moteur de la dictée (verrou du modèle pris à
            // chaque morceau), yt-dlp par les outils ci-dessus, état vers la
            // page (`transcription-status`) ; audio de travail laissé par une
            // app coupée effacé au lancement.
            let handle = app.handle().clone();
            let transcriber = transcription::Transcription::new(transcription::Services::new(
                app.state::<Dictation>().engine(),
                Box::new(transcription::AppFetcher(app.handle().clone())),
                data_dir.join("transcription").join("work"),
                move |status| {
                    let _ = handle.emit(transcription::STATUS_EVENT, status);
                },
            ));
            transcriber.recover(store.as_ref());
            app.manage(transcriber);
            // « Synthétiser » une transcription : état vers la page
            // (`transcription-synthesis`).
            let handle = app.handle().clone();
            app.manage(transcription::synthesis::Synthesizer::new(move |status| {
                let _ = handle.emit(transcription::synthesis::EVENT, status);
            }));
            // Catalogue du ModelHub : cache disque sous le dossier des données.
            app.manage(hub::state::Catalog::new(data_dir.join("modelhub")));
            // Modèles d'images : file des téléchargements (liste complète vers
            // la page à chaque changement, événement `image-downloads`),
            // familles et fiches de Hugging Face (même cache que le ModelHub).
            let image_root = data_dir.join("image-models");
            let handle = app.handle().clone();
            let image_downloads = image_models::ImageDownloads::new(
                move |downloads| {
                    let _ = handle.emit(image_models::DOWNLOADS_EVENT, downloads);
                },
                image_root.clone(),
            );
            if let Some(store) = &store {
                image_downloads.record_installs(store.clone());
            }
            app.manage(image_downloads);
            app.manage(image_models::ImageModels::new(
                image_root,
                data_dir.join("modelhub"),
            ));
            // Dictée : téléchargements des modèles de transcription (liste
            // complète vers la page à chaque changement, événement
            // `speech-downloads` ; statut de la dictée renvoyé quand un modèle
            // est installé) ; identité et icône des notifications.
            let handle = app.handle().clone();
            let speech_downloads = SpeechDownloads::new(
                move |downloads| {
                    let _ = handle.emit(dictation::downloads::DOWNLOADS_EVENT, downloads);
                },
                paths::speech_models_dir(app.handle())?,
            );
            let handle = app.handle().clone();
            speech_downloads.on_installed(move |_| {
                handle.state::<Dictation>().emit_status(&handle);
            });
            app.manage(speech_downloads);
            // Lecture à voix haute : file des voix (dossier `voice-models`,
            // événement `voice-downloads`, suivie aussi par la lecture qui
            // attend sa voix) ; état de la lecture vers la page (événement
            // `read-aloud`) ; lecture automatique branchée sur le moteur de
            // chat, selon le réglage enregistré.
            let voice_models = paths::voice_models_dir(app.handle())?;
            let handle = app.handle().clone();
            app.manage(tts::VoiceDownloads(SpeechDownloads::with_options(
                move |downloads| {
                    handle.state::<tts::ReadAloud>().on_downloads(downloads);
                    let _ = handle.emit(tts::VOICE_DOWNLOADS_EVENT, downloads);
                },
                voice_models.clone(),
                dictation::downloads::Options {
                    test_env: tts::VOICE_MODELS_URL_ENV,
                    find: Arc::new(tts::models::find_item),
                    ..dictation::downloads::Options::default()
                },
            )));
            // Voix installées par une version précédente (autres fichiers) :
            // téléchargées de nouveau sans rien demander ; d'ici là la voix
            // compte comme absente (la lecture propose de la télécharger).
            let outdated = tts::models::outdated(&voice_models);
            let handle = app.handle().clone();
            let read_aloud = app.state::<tts::ReadAloud>();
            read_aloud.configure(tts::service::Backend::real(voice_models), move |state| {
                let _ = handle.emit(tts::READ_ALOUD_EVENT, state);
            });
            for id in outdated {
                crate::app_log!(
                    "chatonlm: voice {id} comes from a previous version, downloading again"
                );
                if let Err(error) = app.state::<tts::VoiceDownloads>().download(id) {
                    crate::app_log!("chatonlm: cannot download the voice {id} again: {error}");
                }
            }
            if let Some(store) = &store
                && let Ok(settings) = store.blocking(|connection| store::settings::get(connection))
            {
                read_aloud.set_auto_read(settings.auto_read);
            }
            // Mode conversation vocale : écoute du système, moteur de
            // transcription de la dictée ; la séance suit ses envois vocaux
            // (observateur du chat) et leur lecture (écouteur de la lecture
            // à voix haute).
            app.manage(voice_mode::VoiceMode::for_app(
                app.handle(),
                voice_mode::audio::system_ear(),
                app.state::<Dictation>().engine(),
            ));
            let handle = app.handle().clone();
            read_aloud.set_voice_listener(move |chat, reading| {
                if let Some(voice_mode) = handle.try_state::<voice_mode::VoiceMode>() {
                    voice_mode.on_reading(chat, reading);
                }
            });
            let handle = app.handle().clone();
            app.state::<ChatEngine>()
                .set_observer(move |chat, event, voice| {
                    handle.state::<tts::ReadAloud>().observe(chat, event, voice);
                    if let Some(voice_mode) = handle.try_state::<voice_mode::VoiceMode>() {
                        voice_mode.observe(chat, event, voice);
                    }
                });
            // Images de la conversation (outil `generate_image`, bouton
            // « Image ») : moteur, modèle choisi et base relus à chaque image.
            app.state::<ChatEngine>()
                .set_painter(Arc::new(chat::images::AppPainter(app.handle().clone())));
            // Travail du moteur hors des réponses (Correction, Étude,
            // polissage, chargements…) : l'autocomplétion de l'éditeur
            // attend pendant ce temps (lien VS Code).
            gpu::activity::install(app.state::<ChatEngine>().work());
            app.state::<Dictation>().setup(app.handle());
            window::create_main_window(app, store.as_ref())?;
            // Reprise des modèles des Ollama de ChatonLM 0.9.x (événement
            // `model-import`) ; celle de l'intégré au premier lancement.
            let handle = app.handle().clone();
            let model_import = local_models::import::service::ModelImport::new(move |state| {
                let _ = handle.emit(local_models::import::EVENT, state);
            });
            // Changement de dossier des modèles coupé : remis en état à chaque
            // lancement, même tant que la reprise automatique est coupée.
            if let Some(store) = store.clone() {
                let (import, data_dir) = (model_import.clone(), data_dir.clone());
                // Ollama intégré d'une 0.9.x resté en vie (plantage) : arrêté
                // avant que la reprise ne déplace ses fichiers (sous Windows,
                // un fichier ouvert ne se renomme pas). Il n'est plus jamais
                // démarré.
                let leftover_dir = data_dir.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        local_models::import::old_builtin::stop_leftover(&leftover_dir)
                    })
                    .await;
                    if local_models::import::service::AUTO_AT_STARTUP {
                        local_models::import::service::at_startup(&import, store, data_dir).await;
                    } else {
                        let _ = local_models::import::folder::recover(&store, &data_dir).await;
                    }
                });
            }
            app.manage(model_import);
            if let Some(store) = store {
                // Accès aux modèles (moteur, distants, recherche web) pour
                // les commandes, Easy Link et le pont.
                llm::setup(app.handle(), store.clone())?;
                app.manage(store);
                // Atelier : projets interrompus par une fermeture mis en
                // pause (rien ne calcule par surprise).
                workshop::app::setup(app.handle());
            }
            app.manage(startup);
            // Mises à jour : moteur prêt avant la zone de notification (qui
            // lit son état), vérification 3 s plus tard.
            updater::setup(app.handle());
            // Easy Link : les bots reliés écoutent dès le lancement.
            easy_link::setup(app.handle());
            // Lien VS Code : point d'accès ouvert dès le lancement s'il est
            // activé.
            bridge::setup(app.handle());
            // Zone de notification, raccourcis globaux, `--dictate`,
            // `--proofread` et `--read-aloud`.
            desktop::setup(app.handle());
            // Signaux d'arrêt du système (Linux) : l'app se ferme comme par
            // Ctrl+Q (voir shutdown.rs).
            shutdown::listen(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // Avec une zone de notification, la fenêtre n'est que masquée.
            WindowEvent::CloseRequested { api, .. } => {
                window::remember_size(window);
                desktop::on_close_requested(window, api);
            }
            // Dépôt natif : ses chemins (absolus ; wry y met aussi les
            // adresses d'un lien glissé) deviennent préparables, une fois
            // chacun. Tauri a déjà émis `tauri://drag-drop` vers la page, mais
            // la page ne peut appeler `stage_paths` qu'une fois ce rappel fini
            // (même fil principal). Un `tauri://drag-drop` émis par la page
            // elle-même ne passe pas ici : il n'autorise rien.
            WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
                window.state::<Staging>().grant(
                    paths
                        .iter()
                        .filter(|path| path.is_absolute())
                        .map(|path| path.to_string_lossy().into_owned()),
                );
                // Aussi transcriptibles (outil Transcription).
                if let Some(transcription) = window.try_state::<transcription::Transcription>() {
                    transcription.grant(
                        paths
                            .iter()
                            .filter(|path| path.is_absolute())
                            .map(|path| path.to_string_lossy().into_owned()),
                    );
                }
            }
            _ => {}
        })
        // Page rechargée : ses flux n'ont plus de destinataire (chat, cours),
        // ses fichiers préparés plus de composer, ses chemins remis plus de
        // destinataire, la séance du mode vocal plus de page qui envoie.
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Started {
                if let Some(voice_mode) = webview.app_handle().try_state::<voice_mode::VoiceMode>()
                {
                    voice_mode.stop();
                }
                webview.app_handle().state::<ChatEngine>().cancel_page();
                webview
                    .app_handle()
                    .state::<study::StudyEngine>()
                    .cancel_streams();
                webview.app_handle().state::<Staging>().clear();
                if let Some(transcription) = webview
                    .app_handle()
                    .try_state::<transcription::Transcription>()
                {
                    transcription.clear_grants();
                }
            }
        })
        // Images des pièces jointes (chatonlm://localhost/...).
        .register_asynchronous_uri_scheme_protocol(
            protocol::SCHEME,
            |context, request, responder| {
                let app = context.app_handle().clone();
                let uri = request.uri().to_string();
                tauri::async_runtime::spawn(async move {
                    let store = app.try_state::<Store>().map(|store| store.inner().clone());
                    let staging = app.state::<Staging>();
                    responder.respond(protocol::handle(store.as_ref(), &staging, &uri).await);
                });
            },
        )
        .manage(ChatEngine::default())
        .manage(gpu::GpuChief::default())
        .manage(Staging::default())
        .manage(desktop::Desktop::default())
        .manage(Dictation::new())
        .manage(proofread::Proofreader::default())
        .manage(proofread::selection::Selection::new())
        .manage(study::StudyEngine::default())
        .manage(tts::ReadAloud::new())
        .manage(tts::selection::ReadSelection::new())
        .invoke_handler(tauri::generate_handler![
            commands::attachments::pick_files,
            commands::attachments::save_image,
            commands::attachments::stage_bytes,
            commands::attachments::stage_clipboard_image,
            commands::attachments::stage_paths,
            commands::attachments::unstage,
            #[cfg(feature = "e2e")]
            commands::attachments::e2e_allow_paths,
            commands::chats::cancel_message,
            commands::chats::compact_chat,
            commands::chats::delete_chat,
            commands::chats::forget_chat,
            commands::chats::get_chat,
            commands::chats::keep_chat,
            commands::chats::list_chats,
            commands::chats::rename_chat,
            commands::chats::send_message,
            commands::chats::set_chat_favorite,
            commands::desktop::close_button_status,
            commands::desktop::menu_entry_status,
            commands::desktop::set_close_to_tray,
            commands::desktop::set_menu_entry,
            commands::documents::save_document,
            commands::dictation::dictation_bind_shortcut,
            commands::dictation::dictation_cancel,
            commands::dictation::dictation_stop_editor,
            commands::dictation::dictation_configure_shortcut,
            commands::dictation::dictation_copy_last,
            commands::dictation::dictation_info,
            commands::dictation::dictation_microphones,
            commands::dictation::dictation_status,
            commands::dictation::dictation_toggle,
            commands::dictation::get_dictation_settings,
            commands::dictation::speech_cancel_download,
            commands::dictation::speech_delete_model,
            commands::dictation::speech_dismiss_download,
            commands::dictation::speech_download,
            commands::dictation::speech_downloads,
            commands::dictation::speech_models,
            commands::dictation::update_dictation_settings,
            commands::tools::tools_cancel,
            commands::tools::tools_install,
            commands::tools::tools_remove,
            commands::tools::tools_status,
            commands::tools::tools_update,
            commands::transcription::transcription_cancel,
            commands::transcription::transcription_delete,
            commands::transcription::transcription_export,
            commands::transcription::transcription_get,
            commands::transcription::transcription_list,
            commands::transcription::transcription_options,
            commands::transcription::transcription_pick_file,
            commands::transcription::transcription_probe,
            commands::transcription::transcription_rename,
            commands::transcription::transcription_start,
            commands::transcription::transcription_status,
            commands::transcription::transcription_synthesis_cancel,
            commands::transcription::transcription_synthesis_status,
            commands::transcription::transcription_synthesize,
            commands::tts::read_aloud,
            commands::tts::read_aloud_state,
            commands::tts::read_aloud_stop,
            commands::tts::read_aloud_study,
            commands::tts::voice_cancel_download,
            commands::tts::voice_delete_model,
            commands::tts::voice_dismiss_download,
            commands::tts::voice_download,
            commands::tts::voice_downloads,
            commands::tts::voice_models,
            commands::bridge::bridge_cancel_pairing,
            commands::bridge::bridge_pair,
            commands::bridge::bridge_set_enabled,
            commands::bridge::bridge_state,
            commands::bridge::bridge_unlink,
            commands::easy_link::easy_link_cancel_pairing,
            commands::easy_link::easy_link_connect,
            commands::easy_link::easy_link_disconnect,
            commands::easy_link::easy_link_pair,
            commands::easy_link::easy_link_set_enabled,
            commands::easy_link::easy_link_set_vscode_notify,
            commands::easy_link::easy_link_state,
            commands::easy_link::easy_link_unlink,
            commands::hub::hub_browse,
            commands::hub::hub_cancel_download,
            commands::hub::hub_pause_download,
            commands::hub::hub_resume_download,
            commands::hub::hub_prioritize_download,
            commands::hub::hub_delete_model,
            commands::hub::hub_dismiss_download,
            commands::hub::hub_download,
            commands::hub::hub_downloads,
            commands::hub::hub_hardware,
            commands::hub::machine_memory,
            commands::hub::hub_home,
            commands::hub::hub_installed,
            commands::hub::hub_readme,
            commands::hub::hub_repo,
            commands::hub::hub_search,
            commands::image_models::image_cancel_download,
            commands::image_models::image_delete_model,
            commands::image_models::image_dismiss_download,
            commands::image_models::image_download,
            commands::image_models::image_downloads,
            commands::image_models::image_machine,
            commands::image_models::image_models,
            commands::image_models::image_repo,
            commands::image_models::image_search,
            commands::image_models::image_use_model,
            commands::image_models::image_settings,
            commands::image_models::image_set_settings,
            commands::erase::erase_user_data,
            commands::engine::colibri_cancel,
            commands::engine::colibri_failures,
            commands::engine::colibri_install,
            commands::engine::colibri_remove,
            commands::engine::colibri_set_enabled,
            commands::engine::colibri_status,
            commands::engine::cuda_cancel,
            commands::engine::cuda_install,
            commands::engine::cuda_remove,
            commands::engine::cuda_set_enabled,
            commands::engine::cuda_status,
            commands::engine::engine_status,
            commands::engine::resources_view,
            commands::engine::open_engine_logs,
            commands::models::get_think_pref,
            commands::models::auto_model,
            commands::models::list_models,
            commands::models::load_model,
            commands::models::model_details,
            commands::models::model_engines,
            commands::models::outdated_models,
            commands::models::recommended_models,
            commands::models::running_models,
            commands::models::set_model_engine,
            commands::models::set_think_pref,
            commands::models::unload_all_models,
            commands::models::unload_model,
            commands::models_import::pick_models_folder,
            commands::models_import::change_engine_models_dir,
            commands::models_import::engine_models_dir,
            commands::models_import::model_import_cancel,
            commands::models_import::model_import_cleanup,
            commands::models_import::model_import_leftovers,
            commands::models_import::model_import_scan,
            commands::models_import::model_import_start,
            commands::models_import::model_import_state,
            commands::platform::app_platform,
            commands::proofread::proofread_cancel,
            commands::proofread::proofread_cancel_all,
            commands::proofread::proofread_last_selection,
            commands::proofread::proofread_run,
            commands::proofread::shortcuts_bind,
            commands::proofread::shortcuts_configure,
            commands::proofread::shortcuts_recording,
            commands::proofread::shortcuts_reset_trigger,
            commands::proofread::shortcuts_set_trigger,
            commands::proofread::shortcuts_status,
            commands::settings::get_settings,
            commands::settings::ui_language,
            commands::settings::update_settings,
            commands::study::study_answer,
            commands::study::study_ask,
            commands::study::study_clarify,
            commands::study::study_create,
            commands::study::study_delete,
            commands::study::study_explain,
            commands::study::study_get,
            commands::study::study_list,
            commands::study::study_notes,
            commands::study::study_pause,
            commands::study::study_progress,
            commands::study::study_regenerate,
            commands::study::study_remedy,
            commands::study::study_replan,
            commands::study::study_retry,
            commands::study::study_save_notes,
            commands::study::study_skip,
            commands::study::study_start,
            commands::study::study_stream_cancel,
            commands::remote::check_remote_provider,
            commands::remote::delete_remote_provider,
            commands::remote::remote_providers,
            commands::remote::save_remote_provider,
            commands::report::bug_report_diagnostic,
            commands::report::send_bug_report,
            commands::report::open_app_logs,
            commands::system::open_external,
            commands::system::quit_app,
            commands::updates::app_versions,
            commands::updates::check_for_updates,
            commands::updates::download_update,
            commands::updates::restart_to_update,
            commands::updates::set_auto_download,
            commands::updates::update_status,
            commands::voice_mode::get_voice_mode_settings,
            commands::voice_mode::update_voice_mode_settings,
            commands::voice_mode::voice_mode_end_turn,
            commands::voice_mode::voice_mode_hold,
            commands::voice_mode::voice_mode_info,
            commands::voice_mode::voice_mode_interrupt,
            commands::voice_mode::voice_mode_mute,
            commands::voice_mode::voice_mode_reply_failed,
            commands::voice_mode::voice_mode_requirements,
            commands::voice_mode::voice_mode_resume,
            commands::voice_mode::voice_mode_start,
            commands::voice_mode::voice_mode_state,
            commands::voice_mode::voice_mode_stop,
            commands::voice_mode::voice_mode_stop_editor,
            commands::web_search::web_search_engine,
            commands::web_search::set_web_search_engine,
            commands::web_search::forget_web_search_secret,
            commands::web_search::check_web_search_engine,
            commands::workshop::workshop_answer,
            commands::workshop::workshop_cancel,
            commands::workshop::workshop_create,
            commands::workshop::workshop_delete,
            commands::workshop::workshop_events,
            commands::workshop::workshop_get,
            commands::workshop::workshop_link_kind,
            commands::workshop::workshop_list,
            commands::workshop::workshop_media_extensions,
            commands::workshop::workshop_model_check,
            commands::workshop::workshop_open_folder,
            commands::workshop::workshop_open_file,
            commands::workshop::workshop_part,
            commands::workshop::workshop_parts,
            commands::workshop::workshop_pause,
            commands::workshop::workshop_pick_dir,
            commands::workshop::workshop_resume,
            commands::workshop::workshop_set_settings,
            commands::workshop::workshop_settings,
            commands::workshop::workshop_sources,
            commands::workshop::workshop_spec,
            #[cfg(feature = "e2e")]
            context_menu::e2e::e2e_last_context_menu,
            startup::database_problem,
            startup::recover_database,
            startup::restore_database_backup,
        ])
        .build(context)
        .expect("error while building ChatonLM")
        .run(|app, event| {
            // Fermeture : fenêtre masquée, services arrêtés proprement (voir
            // `stop_services`), puis le processus web de WebKit (sinon il
            // survit parfois plusieurs secondes à l'app). Une fin de session
            // Windows n'annonce que `Exit` ; une fermeture ordinaire, les
            // deux : l'arrêt n'a lieu qu'une fois (voir shutdown.rs).
            if let RunEvent::ExitRequested { .. } | RunEvent::Exit = event {
                shutdown::on_exit(app);
            }
        });
}

/// Arrête proprement les services, à la fermeture et avant d'installer une
/// mise à jour (« Restart to update »), dans l'ordre de `shutdown::stop` :
/// plus rien de nouveau (séance du mode vocal finie, micro fermé ; Easy Link
/// et lien VS Code fermés) ; les conversations éphémères effacées tout de
/// suite ; puis les cours (partie en cours gardée « en cours », reprise au
/// lancement suivant) et les corrections s'arrêtent ; les réponses en cours
/// s'arrêtent et s'enregistrent ; les téléchargements du ModelHub ferment
/// leur requête (fichiers partiels gardés : un nouveau clic reprend), comme
/// ceux des modèles de transcription, des voix et des modèles d'images
/// (`.part` gardés) ; la dictée en cours est abandonnée et son moteur libéré ;
/// le moteur d'images s'arrête (image en cours abandonnée) ; les éphémères
/// sont effacées de nouveau (une réponse a pu y écrire) ; puis les processus
/// `llama-server` de l'app s'arrêtent. Rien ne redémarre ensuite : l'app
/// quitte ou se relance. Appelée deux fois de suite (mise à jour puis
/// fermeture) : la seconde ne trouve plus rien à arrêter.
pub async fn stop_services(app: &AppHandle) {
    shutdown::stop(&shutdown::AppSteps(app)).await;
}

/// Début de l'arrêt : plus de séance vocale, de bot ni d'extension servis.
fn stop_intake(app: &AppHandle) {
    if let Some(voice_mode) = app.try_state::<voice_mode::VoiceMode>() {
        voice_mode.shutdown();
    }
    // Easy Link : plus d'écoute ni de nouvelle réponse ; celles en cours
    // s'arrêtent avec le moteur de chat (`stop_work`).
    if let Some(easy_link) = app.try_state::<easy_link::EasyLink>() {
        easy_link.shutdown();
    }
    // Lien VS Code : point d'accès fermé, fichier de découverte retiré ; les
    // réponses en cours s'arrêtent avec le moteur de chat (`stop_work`).
    if let Some(bridge) = app.try_state::<bridge::Bridge>() {
        bridge.shutdown();
    }
}

/// Travail en cours arrêté : réponses, cours, corrections, téléchargements,
/// dictée, lecture à voix haute et images.
async fn stop_work(app: &AppHandle) {
    stop_model_work(app);
    let engine = app.state::<ChatEngine>();
    let downloads = app.try_state::<HubDownloads>();
    let speech_downloads = app.try_state::<SpeechDownloads>();
    let voice_downloads = app.try_state::<tts::VoiceDownloads>();
    let image_downloads = app.try_state::<image_models::ImageDownloads>();
    let cuda = app.try_state::<engine::cuda::Cuda>();
    let colibri = app.try_state::<engine::colibri::Colibri>();
    let tools = app.try_state::<tools::Tools>();
    let dictation = app.state::<Dictation>();
    let downloads = async {
        if let Some(downloads) = downloads {
            downloads.stop_all(EXIT_GRACE).await;
        }
    };
    let speech_downloads = async {
        if let Some(downloads) = speech_downloads {
            downloads.stop_all(EXIT_GRACE).await;
        }
    };
    let voice_downloads = async {
        if let Some(downloads) = voice_downloads {
            downloads.stop_all(EXIT_GRACE).await;
        }
    };
    let image_downloads = async {
        if let Some(downloads) = image_downloads {
            downloads.stop_all(EXIT_GRACE).await;
        }
    };
    let cuda = async {
        if let Some(cuda) = cuda {
            cuda.stop_all(EXIT_GRACE).await;
        }
    };
    let colibri = async {
        if let Some(colibri) = colibri {
            colibri.stop_all(EXIT_GRACE).await;
        }
    };
    let tools = async {
        if let Some(tools) = tools {
            tools.stop_all(EXIT_GRACE).await;
        }
    };
    // Transcription et synthèse annulées, audio de travail effacé.
    let transcription = app.try_state::<transcription::Transcription>();
    let synthesizer = app.try_state::<transcription::synthesis::Synthesizer>();
    let transcription = async {
        let transcribing = async {
            if let Some(transcription) = transcription {
                transcription.shutdown(transcription::SHUTDOWN_WAIT).await;
            }
        };
        let synthesizing = async {
            if let Some(synthesizer) = synthesizer {
                synthesizer.shutdown(transcription::SHUTDOWN_WAIT).await;
            }
        };
        tokio::join!(transcribing, synthesizing);
    };
    let images = app.try_state::<image_gen::ImageGen>();
    let images = async {
        if let Some(images) = images {
            images.shutdown().await;
        }
    };
    // Projet de l'Atelier : son état enregistré (en pause) avant l'arrêt
    // des modèles.
    let workshop = app.try_state::<workshop::Workshop>();
    let workshop = async {
        if let Some(workshop) = workshop {
            workshop.shutdown(workshop::service::SHUTDOWN_WAIT).await;
        }
    };
    app.state::<tts::ReadAloud>().shutdown();
    tokio::join!(
        engine.stop_all(EXIT_GRACE),
        downloads,
        speech_downloads,
        voice_downloads,
        image_downloads,
        cuda,
        colibri,
        tools,
        transcription,
        dictation.shutdown(),
        images,
        workshop
    );
}

/// Fin de l'arrêt : processus `llama-server` de l'app toujours arrêtés
/// (quel que soit l'ancien réglage « Unload models when quitting » : ce sont
/// des enfants de l'app).
async fn release_models(app: &AppHandle) {
    if let Some(engine) = app.try_state::<engine::Engine>() {
        engine.shutdown().await;
    }
}

/// Conversations éphémères (de la page et des bots) effacées ; un échec est
/// seulement journalisé (le démarrage suivant les efface).
async fn forget_ephemeral_chats(app: &AppHandle) {
    let Some(store) = app.try_state::<Store>() else {
        return;
    };
    if let Err(error) = store.call(|c| store::chats::forget_all(c)).await {
        crate::app_log!("chatonlm: cannot erase the ephemeral chats: {error}");
    }
}
