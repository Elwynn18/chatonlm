//! Essais des outils réels de l'Atelier contre les faux de l'app : faux
//! moteurs de recherche (`chat::tools::fake_web`), faux site local (celui
//! des essais de `read_page`), Transcription d'essai (faux moteur de parole,
//! faux yt-dlp), faux moteur de texte pour le prêt de la carte. Rien ne
//! sort de la machine.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use parking_lot::Mutex;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::chat::tools::tests::{Reply, Site};
use crate::chat::tools::{FakeWeb, fake_web};
use crate::transcription::tests::Lab;
use crate::workshop::pipeline::types::{
    Answer, Autonomy, Link, MediaFile, ProjectInfo, Question, SourceKind, StateKey,
};
use fake_services::search::Behavior;

/// Délai de lecture d'une page dans ces essais.
const READ_TIMEOUT: Duration = Duration::from_millis(400);

/// Faux hôte : le projet, le journal des événements et des cessions.
struct FakeHost {
    info: ProjectInfo,
    cancel: CancellationToken,
    /// Événements émis et cessions à l'utilisateur (« yield »), dans l'ordre.
    log: Arc<Mutex<Vec<String>>>,
}

impl FakeHost {
    fn new(web: bool, links: &[&str]) -> Arc<FakeHost> {
        Arc::new(FakeHost {
            info: ProjectInfo {
                id: 1,
                title: "Projet".into(),
                task: "Tâche".into(),
                attachments: Vec::new(),
                strategy: None,
                autonomy: Autonomy::Ask,
                app_language: "fr".into(),
                dir: PathBuf::from("unused"),
                links: links
                    .iter()
                    .map(|url| Link {
                        url: (*url).to_owned(),
                        kind: SourceKind::Page,
                    })
                    .collect(),
                media: Vec::new(),
                web,
            },
            cancel: CancellationToken::new(),
            log: Arc::default(),
        })
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().clone()
    }
}

impl Host for FakeHost {
    fn project(&self) -> &ProjectInfo {
        &self.info
    }

    fn emit(&self, kind: EventKind) -> HostFuture<'_, u64> {
        let text = serde_json::to_string(&kind).unwrap();
        self.log.lock().push(text);
        Box::pin(async { 1 })
    }

    fn save(&self, _key: StateKey, _value: Value) -> HostFuture<'_, ()> {
        Box::pin(async {})
    }

    fn load(&self, _key: StateKey) -> HostFuture<'_, Option<Value>> {
        Box::pin(async { None })
    }

    fn ask(&self, _question: Question) -> HostFuture<'_, Answer> {
        Box::pin(async { Answer::Cancelled })
    }

    fn yield_to_user(&self) -> HostFuture<'_, ()> {
        self.log.lock().push("yield".into());
        Box::pin(async {})
    }

    fn write_file<'a>(
        &'a self,
        _rel: &'a str,
        _bytes: &'a [u8],
    ) -> HostFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn cancelled(&self) -> CancellationToken {
        self.cancel.clone()
    }
}

/// Faux site : un article, des refus, une page vide, une page lente.
async fn site() -> Site {
    Site::start(|path| match path {
        "/article" | "/given" => Reply::html(
            "<html><head><title> Semis de mars </title></head>\
             <body><article><p>Semer les tomates en mars, sous abri.</p></article></body></html>",
        ),
        "/missing" => Reply::html("gone").with_status(404),
        "/forbidden" => Reply::html("no").with_status(403),
        "/broken" => Reply::html("oops").with_status(500),
        "/empty" => Reply::html("<html><body></body></html>"),
        "/slow" => Reply::html("<p>tard</p>").delayed(Duration::from_secs(30)),
        _ => Reply::html("<p>autre</p>"),
    })
    .await
}

/// Outils sur les faux : moteurs de recherche de `web`, pages de `site`.
fn tools(
    host: &Arc<FakeHost>,
    web: &FakeWeb,
    site: &Site,
    speech: Option<Speech>,
    card: Option<Card>,
) -> ProjectTools {
    // Pause d'après blocage courte : un essai qui bloque le moteur ne
    // l'attend pas une minute.
    let search = Arc::new(crate::search::WebSearch::with_pause(
        web.store.clone(),
        crate::chat::tools::fake_endpoints(&web.engines),
        Duration::from_millis(50),
    ));
    ProjectTools::new(
        host.clone(),
        search,
        Reader::Testing(site.policy(), READ_TIMEOUT),
        speech,
        card,
    )
}

/// Moteur bloqué : la recherche attend la fin de la pause du moteur et
/// réessaie (au lieu d'échouer aussitôt, et toutes les suivantes avec elle) ;
/// un blocage qui dure est attendu une fois, pas à chaque recherche.
#[tokio::test]
async fn a_blocked_search_waits_for_the_engine_and_tries_again() {
    let web = fake_web().await;
    let site = site().await;
    let host = FakeHost::new(true, &[]);
    let pause = Duration::from_millis(300);
    let search = Arc::new(crate::search::WebSearch::with_pause(
        crate::store::Store::open_in_memory().unwrap(),
        crate::chat::tools::fake_endpoints(&web.engines),
        pause,
    ));
    let tools = ProjectTools::new(
        host.clone(),
        search,
        Reader::Testing(site.policy(), READ_TIMEOUT),
        None,
        None,
    );

    // Bloqué, puis débloqué pendant l'attente : la recherche aboutit.
    web.engines.set("duckduckgo", Behavior::Blocked);
    let (hits, ()) = tokio::join!(tools.search("tomates", "fr"), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        web.engines.set("duckduckgo", Behavior::Ok);
    });
    assert!(!hits.unwrap().is_empty());
    assert_eq!(web.engines.requests().len(), 2);

    // Bloqué pour de bon : trois essais, puis l'échec.
    web.engines.set("duckduckgo", Behavior::Blocked);
    let started = std::time::Instant::now();
    assert_eq!(code(tools.search("semis", "fr").await), "search.blocked");
    assert!(started.elapsed() >= pause * 2, "{:?}", started.elapsed());
    assert_eq!(web.engines.requests().len(), 5);

    // Les recherches suivantes n'attendent plus.
    let started = std::time::Instant::now();
    assert_eq!(code(tools.search("abri", "fr").await), "search.blocked");
    assert!(started.elapsed() < pause, "{:?}", started.elapsed());

    // Un arrêt pendant l'attente est entendu.
    let host = FakeHost::new(true, &[]);
    let search = Arc::new(crate::search::WebSearch::with_pause(
        crate::store::Store::open_in_memory().unwrap(),
        crate::chat::tools::fake_endpoints(&web.engines),
        Duration::from_secs(60),
    ));
    let tools = ProjectTools::new(
        host.clone(),
        search,
        Reader::Testing(site.policy(), READ_TIMEOUT),
        None,
        None,
    );
    let cancel = host.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel();
    });
    assert_eq!(code(tools.search("tomates", "fr").await), "cancelled");
}

fn code<T: std::fmt::Debug>(result: Result<T, ToolError>) -> String {
    result.expect_err("the tool should have failed").code
}

/// L'outil Transcription d'essai, vu d'un projet ; `installed` : un modèle
/// de dictée est installé.
fn speech(lab: &Arc<Lab>, installed: bool) -> Speech {
    let preparing = lab.clone();
    Speech {
        transcription: lab.transcription(),
        store: lab.store(),
        prepare: Arc::new(move |source| {
            let lab = preparing.clone();
            Box::pin(async move {
                let request = match source {
                    MediaSource::File(path) => crate::transcription::file_request(&path),
                    MediaSource::Url(url) => crate::transcription::url_request(&url),
                };
                Ok((lab.prepared(installed), request))
            })
        }),
    }
}

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(120), future)
        .await
        .unwrap_or_else(|_| panic!("{what}: still running"))
}

/// Web coupé : la recherche, la lecture d'une page et la transcription
/// d'une adresse sont refusées sans qu'aucune requête ne parte, sauf pour
/// un lien donné par l'utilisateur à la création.
#[tokio::test]
async fn with_the_web_off_only_a_given_link_is_read() {
    let web = fake_web().await;
    let site = site().await;
    let given = site.url("/given");
    let host = FakeHost::new(false, &[&given]);
    let tools = tools(&host, &web, &site, None, None);

    assert_eq!(code(tools.search("tomates mars", "fr").await), "webOff");
    assert!(web.engines.requests().is_empty(), "a search left");
    assert_eq!(code(tools.read(&site.url("/article")).await), "webOff");
    assert_eq!(
        code(tools.transcribe(Media::Url(&site.url("/video"))).await),
        "webOff"
    );
    assert_eq!(site.hits.load(std::sync::atomic::Ordering::SeqCst), 0);

    // Le lien donné est lu (même écrit autrement : casse de l'hôte, espaces).
    let page = tools.read(&format!("  {given} ")).await.unwrap();
    assert_eq!(page.title, "Semis de mars");
    assert_eq!(page.url, given);
    assert!(page.text.contains("Semer les tomates en mars"), "{page:?}");
    // Un média du projet (fichier) ne dépend pas du web : il va jusqu'à
    // l'outil Transcription (absent ici).
    let file = MediaFile {
        name: "cours.mp3".into(),
        path: "/nowhere/cours.mp3".into(),
    };
    assert_eq!(
        code(tools.transcribe(Media::File(&file)).await),
        "transcription.unavailable"
    );
    // Une vidéo donnée par l'utilisateur aussi.
    assert_eq!(
        code(tools.transcribe(Media::Url(&given)).await),
        "transcription.unavailable"
    );
}

/// Web permis : la recherche rend des résultats (8 au plus) avec titre,
/// adresse et extrait ; toute page publique est lue ; les échecs ont des
/// codes stables.
#[tokio::test]
async fn with_the_web_on_searches_and_pages_answer_with_stable_codes() {
    let web = fake_web().await;
    let site = site().await;
    let host = FakeHost::new(true, &[]);
    let tools = tools(&host, &web, &site, None, None);

    let hits = tools.search("tomates mars", "FR").await.unwrap();
    assert!(!hits.is_empty() && hits.len() <= 8, "{hits:?}");
    assert!(
        hits.iter()
            .all(|hit| !hit.title.is_empty() && hit.url.starts_with("http")),
        "{hits:?}"
    );
    assert!(hits.iter().any(|hit| !hit.snippet.is_empty()), "{hits:?}");
    assert_eq!(web.engines.requests().len(), 1);
    assert_eq!(code(tools.search("  ", "fr").await), "search.invalidQuery");
    web.engines.set("duckduckgo", Behavior::Blocked);
    assert_eq!(code(tools.search("tomates", "fr").await), "search.blocked");

    let page = tools.read(&site.url("/article")).await.unwrap();
    assert_eq!(page.title, "Semis de mars");
    for (path, expected) in [
        ("/missing", "notFound"),
        ("/forbidden", "blocked"),
        ("/broken", "io"),
        ("/empty", "empty"),
        ("/slow", "timeout"),
    ] {
        assert_eq!(code(tools.read(&site.url(path)).await), expected, "{path}");
    }
    assert_eq!(code(tools.read("file:///etc/passwd").await), "blocked");
    // Les règles de l'app : la machine elle-même n'est jamais lue.
    let public = ProjectTools::new(
        host.clone(),
        web.web.search.clone(),
        Reader::Public,
        None,
        None,
    );
    let local = format!("http://127.0.0.1:{}/article", site.addr.port());
    assert_eq!(code(public.read(&local).await), "blocked");
}

/// L'arrêt du projet interrompt une lecture et une recherche en cours, et
/// refuse tout outil ensuite.
#[tokio::test]
async fn stopping_the_project_interrupts_the_web_tools() {
    let web = fake_web().await;
    let site = site().await;
    let host = FakeHost::new(true, &[]);
    let tools = ProjectTools::new(
        host.clone(),
        web.web.search.clone(),
        Reader::Testing(site.policy(), Duration::from_secs(30)),
        None,
        None,
    );
    let stop_soon = || {
        let cancel = host.cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            cancel.cancel();
        })
    };
    let started = std::time::Instant::now();
    let stopping = stop_soon();
    assert_eq!(code(tools.read(&site.url("/slow")).await), "cancelled");
    stopping.await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));
    for result in [
        code(tools.search("tomates", "fr").await),
        code(tools.read(&site.url("/article")).await),
        code(tools.transcribe(Media::Url(&site.url("/video"))).await),
    ] {
        assert_eq!(result, "cancelled");
    }

    // Recherche en cours.
    let host = FakeHost::new(true, &[]);
    let tools = ProjectTools::new(
        host.clone(),
        web.web.search.clone(),
        Reader::Testing(site.policy(), READ_TIMEOUT),
        None,
        None,
    );
    web.engines
        .set("duckduckgo", Behavior::Slow(Duration::from_secs(60)));
    let cancel = host.cancel.clone();
    let stopping = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        cancel.cancel();
    });
    let started = std::time::Instant::now();
    assert_eq!(code(tools.search("tomates", "fr").await), "cancelled");
    stopping.await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// Un fichier joint est remis à la Transcription au moment de transcrire
/// (le projet garde son chemin), attendu jusqu'au bout, et son texte rendu
/// avec son nom ; une vidéo prend le titre donné par yt-dlp.
#[tokio::test(flavor = "multi_thread")]
async fn a_media_file_and_a_video_are_transcribed_to_text() {
    let web = fake_web().await;
    let site = site().await;
    let lab = Arc::new(Lab::new());
    let host = FakeHost::new(true, &[]);
    let tools = tools(&host, &web, &site, Some(speech(&lab, true)), None);

    let path = lab.wav("cours du lundi.wav", 4.0);
    assert!(!lab.transcription().is_granted(&path));
    let file = MediaFile {
        name: "cours du lundi.wav".into(),
        path,
    };
    let transcript = within("file", tools.transcribe(Media::File(&file))).await;
    assert_eq!(
        transcript,
        Ok(Transcript {
            title: "cours du lundi.wav".into(),
            text: "Phrase 0.".into(),
        })
    );
    assert!(!lab.transcription().busy());

    lab.fetch_speech(4.0);
    let video = within(
        "video",
        tools.transcribe(Media::Url("https://example.org/watch?v=abc")),
    )
    .await
    .unwrap();
    assert_eq!(video.title, "CopyrightX: Lecture 3.2");
    assert!(video.text.contains("Phrase"), "{video:?}");
    // Sans prêt de la carte : aucun événement, aucune cession.
    assert!(host.log().is_empty(), "{:?}", host.log());
}

/// Échecs de la transcription : codes de l'outil Transcription, préfixés ;
/// sans modèle de dictée installé : `transcription.noModel`.
#[tokio::test(flavor = "multi_thread")]
async fn transcription_failures_keep_their_code() {
    let web = fake_web().await;
    let site = site().await;
    let lab = Arc::new(Lab::new());
    let host = FakeHost::new(true, &[]);
    let file = MediaFile {
        name: "cours.wav".into(),
        path: lab.wav("cours.wav", 2.0),
    };
    let without_model = tools(&host, &web, &site, Some(speech(&lab, false)), None);
    assert_eq!(
        code(within("no model", without_model.transcribe(Media::File(&file))).await),
        "transcription.noModel"
    );
    let tools = tools(&host, &web, &site, Some(speech(&lab, true)), None);
    // yt-dlp échoue (plan par défaut du faux).
    assert_eq!(
        code(
            within(
                "fetch",
                tools.transcribe(Media::Url("https://example.org/watch?v=abc"))
            )
            .await
        ),
        "transcription.fetch"
    );
    let missing = MediaFile {
        name: "absent.wav".into(),
        path: lab.wav("absent.wav", 1.0) + ".nope",
    };
    assert_eq!(
        code(within("missing", tools.transcribe(Media::File(&missing))).await),
        "transcription.cannotOpen"
    );
}

/// L'arrêt du projet pendant une transcription l'annule (`cancelled`) :
/// plus rien ne tourne ensuite.
#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_project_cancels_its_transcription() {
    let web = fake_web().await;
    let site = site().await;
    let lab = Arc::new(Lab::new());
    lab.fetch_waits();
    let host = FakeHost::new(true, &[]);
    let tools = Arc::new(tools(&host, &web, &site, Some(speech(&lab, true)), None));
    let running = {
        let tools = tools.clone();
        tokio::spawn(async move {
            tools
                .transcribe(Media::Url("https://example.org/watch?v=abc"))
                .await
        })
    };
    within("start", async {
        while !lab.transcription().busy() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    host.cancel.cancel();
    assert_eq!(code(within("stop", running).await.unwrap()), "cancelled");
    within("end", async {
        while lab.transcription().busy() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;

    // Outil abandonné par son appelant (futur lâché sans attendre la fin) :
    // sa transcription est annulée aussi.
    let host = FakeHost::new(true, &[]);
    let again = Arc::new(super::tests::tools(
        &host,
        &web,
        &site,
        Some(speech(&lab, true)),
        None,
    ));
    let running = {
        let again = again.clone();
        tokio::spawn(async move {
            again
                .transcribe(Media::Url("https://example.org/watch?v=abc"))
                .await
        })
    };
    within("second start", async {
        while !lab.transcription().busy() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    // Laisse l'outil arriver à l'attente de la fin.
    tokio::time::sleep(Duration::from_millis(100)).await;
    running.abort();
    within("abandoned", async {
        while lab.transcription().busy() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

/// Une seule transcription à la fois : celle de l'utilisateur est attendue,
/// jamais annulée ; celle du projet passe ensuite.
#[tokio::test(flavor = "multi_thread")]
async fn the_users_transcription_is_waited_for() {
    let web = fake_web().await;
    let site = site().await;
    let lab = Arc::new(Lab::new());
    let host = FakeHost::new(true, &[]);
    let tools = Arc::new(tools(&host, &web, &site, Some(speech(&lab, true)), None));
    // L'utilisateur transcrit un fichier ; son premier morceau est retenu.
    let go = lab.hold_first_piece();
    let theirs = lab.start_user(&lab.wav("perso.wav", 3.0));
    let file = MediaFile {
        name: "projet.wav".into(),
        path: lab.wav("projet.wav", 3.0),
    };
    let running = {
        let tools = tools.clone();
        tokio::spawn(async move { tools.transcribe(Media::File(&file)).await })
    };
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!running.is_finished(), "the project did not wait");
    assert!(lab.transcription().is_running(&theirs));
    go.send(()).unwrap();
    let transcript = within("after the user", running).await.unwrap().unwrap();
    assert_eq!(transcript.title, "projet.wav");
    // Les deux ont été transcrites, chacune en entier.
    assert_eq!(lab.pieces(), 2);
    let never = CancellationToken::new();
    let outcome = lab.transcription().wait(&theirs, &never).await;
    assert!(
        matches!(outcome, Ok(TranscriptionOutcome::Done { .. })),
        "{outcome:?}"
    );
}

/// Faux moteur de texte : un modèle chargé et libre (`loaded`), ou non (pas
/// chargé, ou tenu par un autre travail : le moteur n'arrête alors rien) ;
/// journal partagé avec l'hôte.
struct FakeEngine {
    loaded: bool,
    log: Arc<Mutex<Vec<String>>>,
}

impl TextEngine for FakeEngine {
    fn unload<'a>(&'a self, id: &'a str) -> BoxFuture<'a, bool> {
        self.log.lock().push(format!("unload {id}"));
        let loaded = self.loaded;
        Box::pin(async move { loaded })
    }

    fn gpu_freed(&self) {
        self.log.lock().push("gpu freed".into());
    }
}

fn card(host: &Arc<FakeHost>, loaded: bool) -> Card {
    Card {
        resources: Resources::new(),
        engine: Arc::new(FakeEngine {
            loaded,
            log: host.log.clone(),
        }),
        model: "big/m:Q4_K_M".into(),
    }
}

/// Prêt de la carte : avant l'ouverture du modèle du projet, la
/// transcription attend l'utilisateur puis décharge le modèle de texte du
/// projet ; `GpuLent` et `GpuBack` n'entourent la transcription que si un
/// modèle a vraiment été arrêté. Une fois le modèle du projet ouvert, rien
/// n'est déchargé.
#[tokio::test(flavor = "multi_thread")]
async fn the_card_is_lent_only_when_a_text_model_was_unloaded() {
    let web = fake_web().await;
    let site = site().await;
    let lab = Arc::new(Lab::new());
    let file = MediaFile {
        name: "cours.wav".into(),
        path: lab.wav("cours.wav", 2.0),
    };

    // Modèle de texte chargé : cession, déchargement, prêt annoncé, rendu.
    let host = FakeHost::new(true, &[]);
    let lending = tools(
        &host,
        &web,
        &site,
        Some(speech(&lab, true)),
        Some(card(&host, true)),
    );
    within("lent", lending.transcribe(Media::File(&file)))
        .await
        .unwrap();
    assert_eq!(
        host.log(),
        [
            "yield",
            "unload big/m:Q4_K_M",
            "gpu freed",
            r#"{"type":"gpuLent","to":"transcription"}"#,
            r#"{"type":"gpuBack"}"#,
        ]
    );
    assert_eq!(lab.pieces(), 1);

    // Modèle pas chargé, ou tenu par un autre travail (Étude, synthèse,
    // réponse en cours : le moteur ne l'arrête pas) : rien d'arrêté, aucun
    // événement, la transcription se fait sans prêt.
    let host = FakeHost::new(true, &[]);
    let free = tools(
        &host,
        &web,
        &site,
        Some(speech(&lab, true)),
        Some(card(&host, false)),
    );
    within("free", free.transcribe(Media::File(&file)))
        .await
        .unwrap();
    assert_eq!(host.log(), ["yield", "unload big/m:Q4_K_M"]);

    // Modèle du projet ouvert : il n'est jamais déchargé.
    let host = FakeHost::new(true, &[]);
    let opened = tools(
        &host,
        &web,
        &site,
        Some(speech(&lab, true)),
        Some(card(&host, true)),
    );
    opened.model_opened();
    within("opened", opened.transcribe(Media::File(&file)))
        .await
        .unwrap();
    assert!(host.log().is_empty(), "{:?}", host.log());

    // Échec de la transcription pendant un prêt : la carte est rendue.
    let host = FakeHost::new(true, &[]);
    let failing = tools(
        &host,
        &web,
        &site,
        Some(speech(&lab, false)),
        Some(card(&host, true)),
    );
    assert_eq!(
        code(within("failing", failing.transcribe(Media::File(&file))).await),
        "transcription.noModel"
    );
    assert_eq!(
        host.log().last().map(String::as_str),
        Some(r#"{"type":"gpuBack"}"#)
    );
}

const LENT: &str = r#"{"type":"gpuLent","to":"transcription"}"#;
const BACK: &str = r#"{"type":"gpuBack"}"#;

fn count(host: &FakeHost, event: &str) -> usize {
    host.log().iter().filter(|line| *line == event).count()
}

/// Arrêt du projet pendant une transcription prêtée : `GpuBack` suit
/// toujours `GpuLent`, que l'outil rende `cancelled` (jeton d'arrêt) ou que
/// son futur soit lâché sans être attendu (ce que fait la collecte du
/// pipeline dès que le jeton tombe).
#[tokio::test(flavor = "multi_thread")]
async fn a_lent_card_is_given_back_when_the_project_stops() {
    let web = fake_web().await;
    let site = site().await;
    for abandoned in [true, false] {
        let lab = Arc::new(Lab::new());
        lab.fetch_waits();
        let host = FakeHost::new(true, &[]);
        let tools = Arc::new(tools(
            &host,
            &web,
            &site,
            Some(speech(&lab, true)),
            Some(card(&host, true)),
        ));
        let running = {
            let tools = tools.clone();
            tokio::spawn(async move {
                tools
                    .transcribe(Media::Url("https://example.org/watch?v=abc"))
                    .await
            })
        };
        within("lent", async {
            while !(lab.transcription().busy() && count(&host, LENT) == 1) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        // Laisse l'outil arriver à l'attente de la fin.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(count(&host, BACK), 0);
        if abandoned {
            running.abort();
        } else {
            host.cancel.cancel();
            assert_eq!(code(within("stop", running).await.unwrap()), "cancelled");
        }
        within("given back", async {
            while host.log().last().map(String::as_str) != Some(BACK) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        assert_eq!(
            (count(&host, LENT), count(&host, BACK)),
            (1, 1),
            "{:?}",
            host.log()
        );
        within("end", async {
            while lab.transcription().busy() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
    }
}

/// La transcription de l'utilisateur est attendue AVANT de céder et de
/// prêter : pendant cette attente, son modèle n'est pas déchargé et la carte
/// n'est pas dite prêtée ; le prêt ne commence qu'ensuite.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lent_while_the_users_transcription_runs() {
    let web = fake_web().await;
    let site = site().await;
    let lab = Arc::new(Lab::new());
    let host = FakeHost::new(true, &[]);
    let tools = Arc::new(tools(
        &host,
        &web,
        &site,
        Some(speech(&lab, true)),
        Some(card(&host, true)),
    ));
    let go = lab.hold_first_piece();
    let theirs = lab.start_user(&lab.wav("perso.wav", 3.0));
    let file = MediaFile {
        name: "projet.wav".into(),
        path: lab.wav("projet.wav", 3.0),
    };
    let running = {
        let tools = tools.clone();
        tokio::spawn(async move { tools.transcribe(Media::File(&file)).await })
    };
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!running.is_finished(), "the project did not wait");
    assert!(lab.transcription().is_running(&theirs));
    assert!(host.log().is_empty(), "{:?}", host.log());
    go.send(()).unwrap();
    within("after the user", running).await.unwrap().unwrap();
    assert_eq!(
        host.log(),
        ["yield", "unload big/m:Q4_K_M", "gpu freed", LENT, BACK]
    );
    assert_eq!(lab.pieces(), 2);
}
