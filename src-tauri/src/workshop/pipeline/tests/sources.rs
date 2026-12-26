//! Essais du lot 4 (contrat 113 § 2.6) : collecte, lecture par notes,
//! analyse de documents, recherche documentée, citations et renvois
//! vérifiés par programme, rapport des sources, reprise. Faux modèle, faux
//! socle et faux outils en mémoire (`fake.rs`).

use serde_json::json;

use super::fake::{FakeHost, FakeModel, FakeTools, Reply, Req, filler, form, note, opening};
use super::{direct_fails, nothing, report};
use crate::workshop::pipeline::build::BrickRecord;
use crate::workshop::pipeline::notes::{self, CHUNK_CHARS, MAX_NOTES, SourceNotes};
use crate::workshop::pipeline::types::{
    Activity, Answer, Attachment, Autonomy, BrickState, EventKind, Link, MediaFile, Phase,
    Question, Source, SourceKind, StateKey, Strategy,
};
use crate::workshop::pipeline::{RunEnd, collect, run};

fn warned(host: &FakeHost, code: &str) -> bool {
    host.events()
        .contains(&EventKind::Warning { code: code.into() })
}

fn source_of(host: &FakeHost, n: u32) -> Source {
    serde_json::from_value(host.get(StateKey::Source(n)).expect("source")).unwrap()
}

fn notes_of(host: &FakeHost, n: u32) -> SourceNotes {
    serde_json::from_value(host.get(StateKey::SourceNotes(n)).expect("notes")).unwrap()
}

fn attach(mut host: FakeHost, name: &str, text: &str) -> FakeHost {
    host.info.attachments.push(Attachment {
        name: name.into(),
        text: text.into(),
    });
    host
}

/// Texte d'une page ou d'une transcription : une phrase reconnaissable,
/// puis du remplissage (plus de 200 caractères).
fn body(sentence: &str) -> String {
    format!("{sentence} {}", filler(60))
}

/// Document long (≈ `paragraphs` × 620 caractères), paragraphes distincts,
/// sans nom propre ni nombre à quatre chiffres.
fn long_document(paragraphs: usize) -> String {
    (1..=paragraphs)
        .map(|i| {
            format!(
                "Voici le paragraphe {i} du document sur le compost. {}",
                filler(100)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

// ---------------------------------------------------------------------------
// Collecte

fn collecting_host() -> FakeHost {
    let mut host = attach(
        FakeHost::new(Autonomy::Autonomous).with_strategy(Strategy::Documents),
        "notes.md",
        "Le document joint parle du compost.",
    );
    host.info.links = vec![
        Link {
            url: "https://exemple.org/page".into(),
            kind: SourceKind::Page,
        },
        Link {
            url: "https://video.exemple.org/v".into(),
            kind: SourceKind::Media,
        },
    ];
    host.info.media = vec![MediaFile {
        name: "entretien.mp3".into(),
        path: "/nowhere/entretien.mp3".into(),
    }];
    host
}

fn collecting_tools() -> FakeTools {
    FakeTools::new()
        .page(
            "https://exemple.org/page",
            "Le compost en ville",
            &body("La page dit que le compost mûrit en six mois."),
        )
        .transcript(
            "entretien.mp3",
            "",
            &body("L'entretien dit que le compost se retourne chaque mois."),
        )
}

/// Collecte : dans l'ordre (liens, puis médias), sans modèle ; une source en
/// échec n'arrête rien ; numéros fixés par la position.
#[tokio::test]
async fn collection_goes_in_order_and_survives_a_failed_source() {
    let host = collecting_host();
    // La vidéo n'a pas de transcription : `transcription.noModel`.
    let tools = collecting_tools();
    assert_eq!(collect(&host, &tools).await, None);
    assert_eq!(
        tools.calls(),
        vec![
            "read:https://exemple.org/page",
            "transcribe:https://video.exemple.org/v",
            "transcribe:entretien.mp3",
        ]
    );
    let page = source_of(&host, 2);
    assert_eq!(
        (page.kind, page.name.as_str(), page.url.as_deref()),
        (
            SourceKind::Page,
            "Le compost en ville",
            Some("https://exemple.org/page")
        )
    );
    assert!(!host.has(StateKey::Source(3)));
    let audio = source_of(&host, 4);
    // Sans titre rendu : le nom du fichier.
    assert_eq!(
        (audio.kind, audio.name.as_str(), audio.url.clone()),
        (SourceKind::Media, "entretien.mp3", None)
    );
    assert!(host.has(StateKey::Collected));
    let file = host
        .file(".atelier/sources/02-le-compost-en-ville.md")
        .unwrap();
    assert!(
        file.starts_with("# [2] Le compost en ville\n\nhttps://exemple.org/page\n\nLa page dit")
    );
    assert!(host.file(".atelier/sources/04-entretien-mp3.md").is_some());
    let events = host.events();
    let expected = [
        EventKind::PhaseStarted {
            phase: Phase::Collect,
        },
        EventKind::Activity {
            activity: Activity::ReadingPage {
                url: "https://exemple.org/page".into(),
            },
        },
        EventKind::SourceReady {
            source: page.info(),
        },
        EventKind::Activity {
            activity: Activity::Transcribing {
                name: "https://video.exemple.org/v".into(),
            },
        },
        EventKind::SourceFailed {
            name: "https://video.exemple.org/v".into(),
            kind: SourceKind::Media,
            code: "transcription.noModel".into(),
        },
        EventKind::Warning {
            code: "sourceFailed".into(),
        },
        EventKind::Activity {
            activity: Activity::Transcribing {
                name: "entretien.mp3".into(),
            },
        },
        EventKind::SourceReady {
            source: audio.info(),
        },
        EventKind::PhaseDone {
            phase: Phase::Collect,
        },
    ];
    assert_eq!(events, expected);
    // Aucune cession : pas de modèle de texte pendant la collecte.
    assert_eq!(host.yields.load(std::sync::atomic::Ordering::SeqCst), 0);

    // Le pipeline relit ces sources : pièce jointe 1, page 2, audio 4.
    let model = FakeModel::new(&host.trace, nothing);
    assert!(matches!(
        run(&host, &model, &tools).await,
        RunEnd::Delivered { .. }
    ));
    let direct = &model.of("direct")[0].user;
    for tag in [
        "<source n=\"1\" name=\"notes.md\">",
        "<source n=\"2\" name=\"Le compost en ville\" url=\"https://exemple.org/page\">",
        "<source n=\"4\" name=\"entretien.mp3\">",
    ] {
        assert!(direct.contains(tag), "{tag}");
    }
    assert!(direct.contains("le compost se retourne chaque mois"));
    let report = report(&host);
    assert_eq!(
        report.sources.iter().map(|s| s.n).collect::<Vec<_>>(),
        vec![1, 2, 4]
    );
    assert!(report.warnings.contains(&"sourceFailed".to_owned()));
    // La source manquée est nommée, au rapport et dans sa version lisible.
    assert_eq!(report.sources_failed, vec!["https://video.exemple.org/v"]);
    let readable = host.file(".atelier/rapport.md").unwrap();
    assert!(readable.contains("Une source donnée n'a pas pu être lue ou transcrite"));
    assert!(
        readable.contains("- https://video.exemple.org/v — n'a pas pu être lue ou transcrite\n")
    );
    // Rien de plus n'a été lu ni transcrit par le pipeline.
    assert_eq!(tools.calls().len(), 3);
}

/// Collecte interrompue puis reprise : une source déjà sauvée n'est pas
/// relue ; collecte finie : plus aucun appel.
#[tokio::test]
async fn an_interrupted_collection_resumes_without_reading_again() {
    let host = collecting_host();
    let tools = collecting_tools()
        .transcript(
            "https://video.exemple.org/v",
            "La vidéo",
            &body("La vidéo montre un composteur."),
        )
        .interrupted_at(1, host.token());
    assert_eq!(collect(&host, &tools).await, Some(RunEnd::Cancelled));
    assert!(host.has(StateKey::Source(2)));
    assert!(!host.has(StateKey::Collected));
    // Annulé : rien d'émis pour la source en cours.
    assert!(
        !host
            .events()
            .iter()
            .any(|e| matches!(e, EventKind::SourceFailed { .. }))
    );
    host.resume();
    let tools = collecting_tools().transcript(
        "https://video.exemple.org/v",
        "La vidéo",
        &body("La vidéo montre un composteur."),
    );
    assert_eq!(collect(&host, &tools).await, None);
    // La page n'est pas relue.
    assert_eq!(
        tools.calls(),
        vec![
            "transcribe:https://video.exemple.org/v",
            "transcribe:entretien.mp3"
        ]
    );
    assert_eq!(source_of(&host, 3).name, "La vidéo");
    assert!(host.has(StateKey::Collected));
    // Collecte finie : un nouveau passage ne fait que la phase.
    let again = FakeTools::new();
    assert_eq!(collect(&host, &again).await, None);
    assert!(again.calls().is_empty());
    // Jeton déjà annulé : arrêt immédiat.
    let host = collecting_host();
    host.token().cancel();
    assert_eq!(
        collect(&host, &collecting_tools()).await,
        Some(RunEnd::Cancelled)
    );
}

/// Une page vide (mur de connexion, erreur) n'est pas une source.
#[tokio::test]
async fn an_empty_page_is_a_failed_source() {
    let mut host = FakeHost::new(Autonomy::Autonomous);
    host.info.links = vec![Link {
        url: "https://exemple.org/vide".into(),
        kind: SourceKind::Page,
    }];
    let tools = FakeTools::new().page("https://exemple.org/vide", "Vide", "Connectez-vous.");
    assert_eq!(collect(&host, &tools).await, None);
    assert!(host.events().contains(&EventKind::SourceFailed {
        name: "https://exemple.org/vide".into(),
        kind: SourceKind::Page,
        code: "empty".into(),
    }));
    assert!(!host.has(StateKey::Source(1)));
}

// ---------------------------------------------------------------------------
// Analyse de documents : sources entières

const STUDY: &str = "L'étude de Rennes mesure 35 % de pertes en moins avec un paillage épais. \
                     Elle note que le résultat ne vaut que pour un sol limoneux.";

fn documents_host(autonomy: Autonomy) -> FakeHost {
    attach(
        FakeHost::new(autonomy).with_strategy(Strategy::Documents),
        "etude.md",
        STUDY,
    )
}

/// Des documents qui tiennent sont montrés entiers : aucune lecture ; la
/// règle d'emploi des sources est donnée ; le rapport liste les sources et
/// ne dit plus « faits jugés sans source ».
#[tokio::test]
async fn whole_documents_are_shown_without_any_reading() {
    let host = documents_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, nothing);
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    assert!(model.of("notes").is_empty());
    let direct = &model.of("direct")[0].user;
    assert!(direct.contains(&format!(
        "<source n=\"1\" name=\"etude.md\">\n{STUDY}\n</source>"
    )));
    assert!(direct.contains("HOW TO USE THE SOURCES"));
    assert!(direct.contains("ONLY when the source itself states it"));
    assert!(!direct.contains("reference [n]"));
    assert!(model.of("factJudge")[0].user.contains(STUDY));
    let report = report(&host);
    assert_eq!(report.strategy, Strategy::Documents);
    assert!(!report.read_by_notes);
    assert_eq!(report.sources.len(), 1);
    assert_eq!(
        (
            report.sources[0].n,
            report.sources[0].chunks,
            report.sources[0].cited
        ),
        (1, 0, false)
    );
    assert!(!report.not_checked.contains(&"sources".to_owned()));
    let readable = host.file(".atelier/rapport.md").unwrap();
    assert!(readable.contains("## Sources\n\n- [1] etude.md (document, non citée)"));
    assert!(!readable.contains("sans source vérifiée"));
    // Sans source, le rapport le dit toujours.
    let host = FakeHost::new(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, nothing);
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    assert!(
        super::report(&host)
            .not_checked
            .contains(&"sources".to_owned())
    );
    assert!(
        host.file(".atelier/rapport.md")
            .unwrap()
            .contains("sans source vérifiée")
    );
}

/// L'analyse de documents exige une source lisible.
#[tokio::test]
async fn documents_without_any_source_fail() {
    let host = FakeHost::new(Autonomy::Autonomous).with_strategy(Strategy::Documents);
    let model = FakeModel::new(&host.trace, nothing);
    assert_eq!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Failed {
            code: "noSources".into()
        }
    );
    assert_eq!(model.calls(), 0);
    // Choisie par le modèle sans rien de joint : stratégie générique.
    let host = FakeHost::new(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, |req| {
        (req.role == "strategy").then(|| {
            Reply::Json(json!({"analysis": "a", "strategy": "documents",
                "deliverables": ["d"], "framing_questions": ["q ?", "r ?"]}))
        })
    });
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    assert!(host.events().contains(&EventKind::StrategyChosen {
        strategy: Strategy::Generic,
        unanimous: true
    }));
}

const REAL_QUOTE: &str = "« 35 % de pertes en moins avec un paillage épais »";
const FAKE_QUOTE: &str = "« le paillage épais double toujours les récoltes de tomates »";

fn quoting(quotes: &str) -> String {
    format!(
        "# Guide du balcon\n\n{} L'étude écrit {quotes}.",
        filler(985)
    )
}

/// Une citation introuvable dans les sources est bloquante : la correction
/// ciblée la reçoit (« citer exactement ou retirer les guillemets ») ;
/// corrigée, la version est livrée et la citation exacte est comptée.
#[tokio::test]
async fn an_invented_quote_is_blocking_then_fixed() {
    let host = documents_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, |req| match req.role.as_str() {
        "direct" => Some(Reply::Text(quoting(&format!(
            "{REAL_QUOTE} et {FAKE_QUOTE}"
        )))),
        "directFix" => Some(Reply::Text(quoting(REAL_QUOTE))),
        _ => None,
    });
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    let first = host
        .events()
        .into_iter()
        .find_map(|e| match e {
            EventKind::BrickChecks {
                id: 0,
                attempt: 0,
                checks,
            } => Some(checks),
            _ => None,
        })
        .unwrap();
    let quote: Vec<_> = first.iter().filter(|c| c.criterion == "quote").collect();
    assert_eq!(quote.len(), 1);
    assert!(quote[0].blocking && !quote[0].passed);
    assert_eq!(
        quote[0].where_.as_deref(),
        Some("le paillage épais double toujours les récoltes de tomates")
    );
    let fix = &model.of("directFix")[0].user;
    assert!(fix.contains(
        "the passage «le paillage épais double toujours les récoltes de tomates» is between \
         quotation marks but these words are not found in any source"
    ));
    let doc = host.file("guide-du-balcon.md").unwrap();
    assert!(doc.contains(REAL_QUOTE) && !doc.contains("double toujours"));
    let report = report(&host);
    assert_eq!((report.quotes_checked, report.quotes_found), (1, 1));
    assert!(report.sources[0].cited);
    assert_eq!(report.to_review, 0);
    assert!(
        host.file(".atelier/rapport.md")
            .unwrap()
            .contains("Passages entre guillemets retrouvés mot pour mot dans les sources : 1 / 1")
    );
}

/// La correction ne retire pas la fausse citation : le programme retire ses
/// guillemets (signalé), le livrable ne garde aucune fausse citation mot
/// pour mot.
#[tokio::test]
async fn a_quote_left_by_the_fix_loses_its_quotation_marks() {
    let host = documents_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, |req| match req.role.as_str() {
        "direct" | "directFix" => Some(Reply::Text(quoting(FAKE_QUOTE))),
        _ => None,
    });
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    // Version directe gardée (pas de plan pour une citation).
    assert!(model.of("plan").is_empty());
    let doc = host.file("guide-du-balcon.md").unwrap();
    assert!(
        doc.contains("L'étude écrit le paillage épais double toujours les récoltes de tomates.")
    );
    assert!(!doc.contains('«'));
    let report = report(&host);
    assert!(!report.checks.iter().any(|c| c.criterion == "quote"));
    let flag = report
        .checks
        .iter()
        .find(|c| c.criterion == "quoteRemoved")
        .expect("signalement");
    assert!(!flag.blocking);
    assert_eq!((report.quotes_checked, report.to_review), (0, 0));
}

/// Un nombre absent des sources est signalé (jamais bloquant), rendu au
/// juge d'exactitude, compté au rapport.
#[tokio::test]
async fn figures_absent_from_the_sources_are_flagged() {
    let host = documents_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, |req| {
        (req.role == "direct").then(|| {
            Reply::Text(format!(
                "# Guide du balcon\n\n{} Le paillage évite 35 % des pertes, et 82 % des jardiniers \
                 l'adoptent.",
                filler(985)
            ))
        })
    });
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    assert!(model.of("directFix").is_empty());
    assert!(
        model.of("factJudge")[0]
            .user
            .contains("the figure «82 %» appears in none of the sources")
    );
    let report = report(&host);
    assert_eq!((report.figures_checked, report.figures_missing), (2, 1));
    let flags: Vec<_> = report
        .checks
        .iter()
        .filter(|c| c.criterion == "figure")
        .collect();
    assert_eq!(flags.len(), 1);
    assert!(!flags[0].blocking);
    assert_eq!(flags[0].evidence, "82 %");
}

// ---------------------------------------------------------------------------
// Lecture par notes

/// Hôte dont le document dépasse la place d'un contexte de 16 384 jetons
/// (24 000 caractères).
fn reading_host(text: &str) -> FakeHost {
    attach(
        FakeHost::new(Autonomy::Autonomous).with_strategy(Strategy::Documents),
        "long.md",
        text,
    )
}

fn small_context(host: &FakeHost, script: fn(&Req) -> Option<Reply>) -> FakeModel {
    let mut model = FakeModel::new(&host.trace, script);
    model.context = 16_384;
    model
}

/// Un document trop long pour les consignes est lu par notes : une requête
/// par morceau, notes sauvées et écrites, la version directe et le juge
/// reçoivent les notes (jamais un document coupé).
#[tokio::test]
async fn a_long_document_is_read_by_notes() {
    let text = long_document(45);
    let chunks = notes::chunks(&text, CHUNK_CHARS);
    assert!(chunks.len() >= 4);
    let host = reading_host(&text);
    let model = small_context(&host, nothing);
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    let reads = model.of("notes");
    assert_eq!(reads.len(), chunks.len());
    for (read, chunk) in reads.iter().zip(&chunks) {
        assert_eq!(read.passage(), chunk);
        assert!(read.user.contains("SOURCE [1] (passage "));
        assert!(
            read.user
                .contains("<passage source=\"1\" name=\"long.md\">\n")
        );
    }
    // La spécification a vu un aperçu, dit comme tel.
    let spec = &model.of("spec")[0].user;
    assert!(spec.contains("[… opening only]") && spec.contains("Size: "));
    let total = u32::try_from(chunks.len()).unwrap();
    assert!(host.events().contains(&EventKind::Activity {
        activity: Activity::ReadingSource {
            source: 1,
            chunk: 2,
            chunks: total
        }
    }));
    let saved = notes_of(&host, 1);
    assert_eq!((saved.chunks, saved.notes.len()), (total, chunks.len()));
    assert_eq!(saved.quotes_dropped, 0);
    assert!(saved.notes.iter().all(|n| !n.quote.is_empty()));
    let file = host.file(".atelier/notes/01.md").unwrap();
    assert!(file.starts_with("# [1] long.md\n\n## 1\n\n- La source 1 dit : Voici le paragraphe 1"));
    // Toutes les notes tiennent : version directe, avec les notes.
    let direct = &model.of("direct")[0].user;
    assert!(direct.contains("The reading notes below"));
    assert!(direct.contains("Exact words: \"Voici le paragraphe 1 du document sur le\""));
    assert!(!direct.contains("[… cut]"));
    assert!(direct.contains("HOW TO USE THE SOURCES"));
    let judge = &model.of("factJudge")[0].user;
    assert!(judge.contains("The reading notes below"));
    assert!(!warned(&host, "attachmentsCut"));
    let report = report(&host);
    assert!(report.read_by_notes);
    assert_eq!(
        (report.sources[0].chunks, report.sources[0].notes),
        (total, total)
    );
    assert!(!report.not_checked.contains(&"documents".to_owned()));
    assert!(
        host.file(".atelier/rapport.md")
            .unwrap()
            .contains("elles ont été lues par notes")
    );
}

/// Par parties : chaque section reçoit des notes choisies, le juge les
/// mêmes ; le plan en voit le sommaire.
#[tokio::test]
async fn parts_and_their_judge_get_the_notes() {
    let host = reading_host(&long_document(45));
    let model = small_context(&host, direct_fails);
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    let plan = &model.of("plan")[0].user;
    assert!(plan.contains("MATERIAL\nThe reading notes below"));
    assert!(!plan.contains("Exact words"));
    let sections = model.of("section");
    assert!(!sections.is_empty());
    for section in sections.iter().filter(|s| s.about("Les cultures")) {
        assert!(section.user.contains("The reading notes below"));
        assert!(section.user.contains("Exact words: \"Voici le paragraphe"));
        assert!(section.user.contains("HOW TO USE THE SOURCES"));
        assert!(
            section
                .user
                .contains("Name the studies, the years and the exact figures")
        );
    }
    let judged = model.of("factJudge");
    assert!(
        judged
            .iter()
            .filter(|j| j.about("Les cultures"))
            .all(|j| j.user.contains("The reading notes below"))
    );
}

/// Une citation inventée par la lecture est retirée de sa note (qui reste,
/// comme fait non cité), comptée et dite.
#[tokio::test]
async fn an_invented_reading_quote_is_dropped() {
    fn inventing(req: &Req) -> Option<Reply> {
        (req.role == "notes" && req.n == 0).then(|| {
            Reply::Json(json!({"notes": [
                note("Le compost mûrit vite.", "le compost mûrit en trois jours seulement", "", ""),
                note("Le paragraphe 1 ouvre le document.", &opening(req.passage(), 6), "", ""),
            ]}))
        })
    }
    let host = reading_host(&long_document(45));
    let model = small_context(&host, inventing);
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    let saved = notes_of(&host, 1);
    assert_eq!(saved.quotes_dropped, 1);
    assert_eq!(
        (saved.notes[0].fact.as_str(), saved.notes[0].quote.as_str()),
        ("Le compost mûrit vite.", "")
    );
    assert!(!saved.notes[1].quote.is_empty());
    assert!(warned(&host, "quotesDropped"));
    assert!(
        !host
            .file(".atelier/notes/01.md")
            .unwrap()
            .contains("trois jours")
    );
    let report = report(&host);
    assert_eq!(report.sources[0].quotes_dropped, 1);
    assert!(report.warnings.contains(&"quotesDropped".to_owned()));
    // La consigne ne montre pas la citation inventée.
    assert!(!model.of("direct")[0].user.contains("trois jours seulement"));
}

fn full(req: &Req) -> Reply {
    let notes: Vec<_> = (0..MAX_NOTES)
        .map(|i| note(&format!("Fait {i} du passage {}.", req.n), "", "", ""))
        .collect();
    Reply::Json(json!({ "notes": notes }))
}

/// Plafond atteint : le morceau est coupé en deux et relu (une fois) ; ses
/// premières notes sont remplacées par celles des moitiés.
#[tokio::test]
async fn a_capped_chunk_is_halved_and_read_again() {
    fn capped_once(req: &Req) -> Option<Reply> {
        (req.role == "notes" && req.n == 0).then(|| full(req))
    }
    let text = long_document(45);
    let chunks = notes::chunks(&text, CHUNK_CHARS);
    let host = reading_host(&text);
    let model = small_context(&host, capped_once);
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    let reads = model.of("notes");
    assert_eq!(reads.len(), chunks.len() + 2);
    // Les deux moitiés du premier morceau, lues juste après lui.
    let (first, second) = notes::halves(&chunks[0]).unwrap();
    assert_eq!(reads[1].passage(), first);
    assert_eq!(reads[2].passage(), second);
    assert_eq!(reads[3].passage(), chunks[1]);
    for key in [1, 1_001, 1_002] {
        assert!(host.has(StateKey::Reading {
            source: 1,
            chunk: key
        }));
    }
    let saved = notes_of(&host, 1);
    // Les 25 notes du premier passage ont laissé la place à celles des moitiés.
    assert!(!saved.notes.iter().any(|n| n.fact.starts_with("Fait ")));
    assert_eq!(saved.notes.len(), chunks.len() + 1);
    assert!(!saved.capped);
    assert!(!warned(&host, "notesCapped"));

    // Encore au plafond après la recoupe : dit, pas recoupé une seconde fois.
    fn always_capped(req: &Req) -> Option<Reply> {
        (req.role == "notes" && req.n <= 2).then(|| full(req))
    }
    let host = reading_host(&text);
    let model = small_context(&host, always_capped);
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    assert_eq!(model.of("notes").len(), chunks.len() + 2);
    assert!(notes_of(&host, 1).capped);
    // Deux moitiés au plafond : dit une seule fois.
    let capped = host
        .events()
        .iter()
        .filter(|e| {
            **e == EventKind::Warning {
                code: "notesCapped".into(),
            }
        })
        .count();
    assert_eq!(capped, 1);
    assert!(report(&host).warnings.contains(&"notesCapped".to_owned()));
}

/// Couverture : des noms propres et une année du morceau absents de ses
/// notes → UNE requête de complément, pas une de plus même s'il en reste.
#[tokio::test]
async fn missing_names_trigger_a_single_completion_request() {
    fn completing(req: &Req) -> Option<Reply> {
        (req.role == "notesMore").then(|| {
            Reply::Json(json!({"notes": [note(
                "Le banc RULER mesure la longueur utile d'un contexte.",
                "le banc RULER mesure la longueur utile",
                "RULER", "2024")]}))
        })
    }
    let text = format!(
        "{}\n\nSelon ses auteurs, le banc RULER mesure la longueur utile, et NoLiMa le confirme \
         en 2024.\n\n{}",
        long_document(20),
        long_document(25)
    );
    let host = reading_host(&text);
    let model = small_context(&host, completing);
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    let more = model.of("notesMore");
    assert_eq!(more.len(), 1, "une seule requête de complément");
    assert!(
        more[0]
            .user
            .contains("appear in the passage and in none of the notes: RULER, NoLiMa, 2024.")
    );
    assert!(
        more[0]
            .user
            .contains("Notes already taken from this passage:\n- La source 1 dit")
    );
    assert!(host.events().iter().any(|e| matches!(
        e,
        EventKind::Activity {
            activity: Activity::CompletingNotes { source: 1, .. }
        }
    )));
    let saved = notes_of(&host, 1);
    let added = saved
        .notes
        .iter()
        .find(|n| n.study == "RULER")
        .expect("note ajoutée");
    assert_eq!(
        (added.year.as_str(), added.quote.is_empty()),
        ("2024", false)
    );
    // NoLiMa reste absent : compté, sans autre requête.
    assert_eq!((saved.landmarks, saved.landmarks_missing), (3, 1));
    // Couverture dite au rapport (jamais bloquante).
    let source = &report(&host).sources[0];
    assert_eq!((source.landmarks, source.landmarks_missing), (3, 1));
    assert!(
        host.file(".atelier/rapport.md")
            .unwrap()
            .contains("noms et années de la source repris dans les notes : 2 / 3")
    );
}

/// Lecture interrompue à chaque requête puis reprise : rien n'est relu.
#[tokio::test]
async fn an_interrupted_reading_resumes_without_reading_again() {
    let text = long_document(45);
    let host = reading_host(&text);
    let reference = small_context(&host, nothing);
    assert!(matches!(
        run(&host, &reference, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    let total = reference.calls();
    let doc = host.file("guide-du-balcon.md").unwrap();
    let reads = reference.of("notes").len();
    // Requêtes de lecture : après la spécification (rang 1), une par morceau.
    for k in 1..=reads + 1 {
        let host = reading_host(&text);
        let first = small_context(&host, nothing).interrupted_at(k, host.token());
        assert_eq!(
            run(&host, &first, &FakeTools::new()).await,
            RunEnd::Cancelled,
            "interruption {k}"
        );
        host.resume();
        let second = small_context(&host, nothing);
        assert!(matches!(
            run(&host, &second, &FakeTools::new()).await,
            RunEnd::Delivered { .. }
        ));
        // La requête interrompue est comptée par le faux modèle, pas refaite
        // en double.
        assert_eq!(
            first.calls() + second.calls(),
            total + 1,
            "interruption {k}"
        );
        assert_eq!(
            first.of("notes").len() + second.of("notes").len(),
            reads,
            "interruption {k}"
        );
        assert_eq!(host.file("guide-du-balcon.md").unwrap(), doc);
    }
    // Notes d'une source sauvées : plus aucune lecture à un nouveau passage.
    let again = small_context(&host, nothing);
    host.state
        .lock()
        .unwrap()
        .remove(&StateKey::Delivered.name());
    assert!(matches!(
        run(&host, &again, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    assert!(again.of("notes").is_empty());
}

// ---------------------------------------------------------------------------
// Recherche documentée

const QUERIES: [&str; 4] = [
    "mesure contexte",
    "context length benchmark",
    "limites contexte",
    "pratiques contexte",
];

fn research_host(autonomy: Autonomy) -> FakeHost {
    let mut host = FakeHost::new(autonomy).with_strategy(Strategy::Research);
    host.info.web = true;
    host
}

/// Le web d'essai : quatre pages lisibles, une cassée, une recherche en
/// échec, des doublons.
fn web() -> FakeTools {
    FakeTools::new()
        .results(
            QUERIES[0],
            &["https://a.org/1", "https://a.org/2", "https://a.org/3"],
        )
        .results(QUERIES[1], &["https://b.org/1", "https://a.org/1#haut"])
        .results(
            QUERIES[2],
            &["https://c.org/1", "https://c.org/2", "https://www.a.org/1/"],
        )
        .failing_search(QUERIES[3], "search.timeout")
        .page(
            "https://a.org/1",
            "Page A1",
            &body("RULER mesure une longueur utile de 16 000 jetons."),
        )
        .page(
            "https://a.org/2",
            "Page A2",
            &body("NoLiMa voit le rappel chuter à 32 000 jetons."),
        )
        .page(
            "https://a.org/3",
            "Page A3",
            &body("Une troisième page du même site."),
        )
        .page(
            "https://b.org/1",
            "Page B1",
            &body("Le milieu d'un long contexte est mal relu."),
        )
        .broken("https://c.org/1", "timeout")
        .page(
            "https://c.org/2",
            "",
            &body("La qualité baisse quand le contexte s'allonge."),
        )
}

fn cited_direct(req: &Req) -> Option<Reply> {
    (req.role == "direct").then(|| {
        Reply::Text(format!(
            "# Guide du balcon\n\n{} RULER mesure une longueur utile de 16 000 jetons [1]. Le \
             milieu d'un long contexte est mal relu [2].\n\n## Références\n\n- [1] une liste \
             écrite par le modèle",
            filler(975)
        ))
    })
}

/// Recherche documentée de bout en bout : accord regroupé (une question,
/// toutes les requêtes), recherches, pages dédoublonnées et plafonnées, page
/// en échec sautée, pages lues devenues sources, renvois, bibliographie des
/// seules sources citées.
#[tokio::test]
async fn research_asks_once_reads_pages_and_cites_them() {
    let host = research_host(Autonomy::Ask);
    let model = FakeModel::new(&host.trace, cited_direct);
    let tools = web();
    assert!(matches!(
        run(&host, &model, &tools).await,
        RunEnd::Delivered { .. }
    ));
    // UNE question d'accord, toutes les requêtes, une par ligne.
    let asked: Vec<Question> = host
        .questions()
        .into_iter()
        .filter(|q| matches!(q, Question::ApproveAction { .. }))
        .collect();
    assert_eq!(
        asked,
        vec![Question::ApproveAction {
            tool: "webSearch".into(),
            target: QUERIES.join("\n")
        }]
    );
    // Recherches, puis lectures tour à tour (une page par question, puis
    // une deuxième) : a.org/3 écartée (2 pages par site), doublons écartés,
    // c.org/1 en échec remplacée aussitôt par la suivante de sa question.
    assert_eq!(
        tools.calls(),
        vec![
            "search:mesure contexte",
            "search:context length benchmark",
            "search:limites contexte",
            "search:pratiques contexte",
            "read:https://a.org/1",
            "read:https://c.org/1",
            "read:https://c.org/2",
            "read:https://b.org/1",
            "read:https://a.org/2",
        ]
    );
    assert!(host.events().contains(&EventKind::Activity {
        activity: Activity::Searching { n: 2, total: 4 }
    }));
    assert!(host.events().contains(&EventKind::Activity {
        activity: Activity::WritingQuestions
    }));
    let names: Vec<(u32, String)> = (1..=4)
        .map(|n| {
            let source = source_of(&host, n);
            (source.n, source.name)
        })
        .collect();
    assert_eq!(
        names,
        vec![
            (1, "Page A1".to_owned()),
            // Sans titre : celui du résultat de recherche.
            (2, "Titre https://c.org/2".to_owned()),
            (3, "Page B1".to_owned()),
            (4, "Page A2".to_owned()),
        ]
    );
    let ready = host
        .events()
        .iter()
        .filter(|e| matches!(e, EventKind::SourceReady { .. }))
        .count();
    assert_eq!(ready, 4);
    assert!(warned(&host, "pageSkipped") && warned(&host, "searchFailed"));
    assert!(!warned(&host, "fewSources"));
    // La version directe voit les pages entières, numérotées, et la règle
    // des renvois.
    let direct = &model.of("direct")[0].user;
    assert!(direct.contains("<source n=\"4\" name=\"Page A2\" url=\"https://a.org/2\">"));
    assert!(direct.contains("Follow every fact taken from a source with its reference [n]"));
    assert!(
        model.of("factJudge")[0]
            .user
            .contains("A claim followed by a reference [n] is wrong")
    );
    // Bibliographie par programme : seules les sources citées, numéros
    // inchangés ; la liste du modèle est retirée.
    let doc = host.file("guide-du-balcon.md").unwrap();
    assert!(doc.ends_with(
        "mal relu [2].\n\n## Sources\n\n- [1] Page A1 — https://a.org/1\n- [2] Titre \
         https://c.org/2 — https://c.org/2\n"
    ));
    assert!(!doc.contains("Références") && !doc.contains("Page A2"));
    let report = report(&host);
    assert_eq!(report.strategy, Strategy::Research);
    assert_eq!(
        report
            .sources
            .iter()
            .map(|s| (s.n, s.cited))
            .collect::<Vec<_>>(),
        vec![(1, true), (2, true), (3, false), (4, false)]
    );
    // La bibliographie ne compte pas dans la longueur.
    assert!(report.words < 1_010);
    for code in ["pageSkipped", "searchFailed"] {
        assert!(report.warnings.contains(&code.to_owned()));
    }
    let readable = host.file(".atelier/rapport.md").unwrap();
    assert!(readable.contains("- [4] Page A2 — https://a.org/2 (page, non citée)"));
    assert!(readable.contains("- [1] Page A1 — https://a.org/1 (page, citée)"));
}

/// Recherches refusées : le projet s'arrête (`webDenied`), rien n'est
/// cherché. En autonomie « accepter les actions » : aucune question.
#[tokio::test]
async fn a_refused_search_stops_the_project() {
    let host = research_host(Autonomy::Ask).answering(vec![
        Answer::Framing(vec!["a".into(), "b".into()]),
        Answer::Action(false),
    ]);
    let model = FakeModel::new(&host.trace, cited_direct);
    let tools = web();
    assert_eq!(
        run(&host, &model, &tools).await,
        RunEnd::Failed {
            code: "webDenied".into()
        }
    );
    assert!(tools.calls().is_empty());
    assert!(host.events().contains(&EventKind::Error {
        code: "webDenied".into()
    }));

    let host = research_host(Autonomy::AcceptActions);
    let model = FakeModel::new(&host.trace, cited_direct);
    assert!(matches!(
        run(&host, &model, &web()).await,
        RunEnd::Delivered { .. }
    ));
    assert!(
        !host
            .questions()
            .iter()
            .any(|q| matches!(q, Question::ApproveAction { .. }))
    );
}

/// Web coupé : la recherche imposée échoue (`webOff`) ; non imposée, elle
/// n'est pas proposée (un vote pour elle ne compte pas).
#[tokio::test]
async fn without_the_web_research_is_not_offered() {
    let mut host = research_host(Autonomy::Autonomous);
    host.info.web = false;
    let model = FakeModel::new(&host.trace, nothing);
    let tools = web();
    assert_eq!(
        run(&host, &model, &tools).await,
        RunEnd::Failed {
            code: "webOff".into()
        }
    );
    assert_eq!((model.calls(), tools.calls().len()), (0, 0));

    fn votes_research(req: &Req) -> Option<Reply> {
        (req.role == "strategy").then(|| {
            Reply::Json(json!({"analysis": "a", "strategy": "research",
                "deliverables": ["d"], "framing_questions": ["q ?", "r ?"]}))
        })
    }
    let host = FakeHost::new(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, votes_research);
    let tools = web();
    assert!(matches!(
        run(&host, &model, &tools).await,
        RunEnd::Delivered { .. }
    ));
    assert!(host.events().contains(&EventKind::StrategyChosen {
        strategy: Strategy::Generic,
        unanimous: false
    }));
    assert!(model.of("questions").is_empty() && tools.calls().is_empty());
    assert!(!model.of("strategy")[0].user.contains("research"));
    // Web permis : le même vote unanime mène la recherche.
    let mut host = FakeHost::new(Autonomy::Autonomous);
    host.info.web = true;
    let model = FakeModel::new(&host.trace, |req| {
        votes_research(req).or_else(|| cited_direct(req))
    });
    assert!(matches!(
        run(&host, &model, &web()).await,
        RunEnd::Delivered { .. }
    ));
    assert_eq!(super::report(&host).strategy, Strategy::Research);
}

/// Trop peu de pages : moins de 2 lues et aucune autre source → `noSources` ;
/// moins de 4 → avertissement `fewSources` gardé au rapport.
#[tokio::test]
async fn too_few_pages_fail_or_warn() {
    let one = || {
        FakeTools::new()
            .results(QUERIES[0], &["https://a.org/1", "https://x.org/absente"])
            .page("https://a.org/1", "Page A1", &body("Une seule page."))
    };
    let host = research_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, cited_direct);
    assert_eq!(
        run(&host, &model, &one()).await,
        RunEnd::Failed {
            code: "noSources".into()
        }
    );
    // Avec une pièce jointe, une seule page suffit ; elle prend le numéro 2.
    let host = attach(research_host(Autonomy::Autonomous), "notes.md", STUDY);
    let model = FakeModel::new(&host.trace, cited_direct);
    assert!(matches!(
        run(&host, &model, &one()).await,
        RunEnd::Delivered { .. }
    ));
    assert_eq!(source_of(&host, 2).name, "Page A1");
    let report = report(&host);
    assert!(report.warnings.contains(&"fewSources".to_owned()));
    assert_eq!(
        report.sources.iter().map(|s| s.n).collect::<Vec<_>>(),
        vec![1, 2]
    );
    // Les questions de recherche ont vu la pièce jointe.
    assert!(model.of("questions")[0].user.contains("already at hand"));
}

fn record(host: &FakeHost, id: u32) -> BrickRecord {
    serde_json::from_value(host.get(StateKey::Brick(id)).expect("partie")).unwrap()
}

/// Par parties : un renvoi inconnu et une section sans aucun renvoi sont
/// bloquants (correction ciblée) ; ce que la correction laisse est retiré
/// par programme (renvoi) ou reste « à revoir » (aucun renvoi).
#[tokio::test]
async fn unknown_references_and_uncited_sections_are_blocking() {
    fn script(req: &Req) -> Option<Reply> {
        if let Some(reply) = direct_fails(req) {
            return Some(reply);
        }
        let section = |refs: &str| {
            Reply::Text(format!(
                "## {}\n\n{} Le rappel chute {refs}.",
                req.section().unwrap_or_default(),
                filler(390)
            ))
        };
        match req.role.as_str() {
            "direct" => cited_direct(req),
            // Renvoi inconnu, encore là après la correction.
            "section" | "fix" if req.about("Les cultures") => Some(section("[1][9]")),
            // Aucun renvoi, puis corrigée.
            "section" if req.about("Le calendrier") => Some(section("sans renvoi")),
            "fix" if req.about("Le calendrier") => Some(section("[3]")),
            _ => None,
        }
    }
    let host = research_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, script);
    assert!(matches!(
        run(&host, &model, &web()).await,
        RunEnd::Delivered { .. }
    ));
    let fixes = model.of("fix");
    let crops = fixes.iter().find(|f| f.about("Les cultures")).unwrap();
    assert!(
        crops
            .user
            .contains("the reference [9] matches no source: use only the numbers of the sources")
    );
    let calendar = fixes.iter().find(|f| f.about("Le calendrier")).unwrap();
    assert!(calendar.user.contains("the text cites no source"));
    // Le plan a vu les sources ; les sections, la règle des renvois.
    assert!(model.of("plan")[0].user.contains("MATERIAL\n"));
    assert!(
        model.of("planJudge")[0]
            .user
            .contains("Template (documented research)")
    );
    let section = &model.of("section")[0].user;
    assert!(section.contains("Follow each fact with the reference [n] of its source."));
    // « Les cultures » : le renvoi inconnu est retiré par programme.
    let crops = record(&host, 2);
    assert!(crops.text.contains("Le rappel chute [1]."));
    assert!(!crops.text.contains("[9]"));
    assert_eq!(crops.state, BrickState::Done);
    let flag = crops
        .checks
        .iter()
        .find(|c| c.criterion == "citationRemoved")
        .expect("signalement");
    assert_eq!(
        (flag.blocking, flag.where_.as_deref()),
        (false, Some("[9]"))
    );
    assert!(!crops.checks.iter().any(|c| c.criterion == "citation"));
    // « Le calendrier » : corrigée, elle cite.
    let calendar = record(&host, 3);
    assert!(calendar.text.contains("[3]"));
    assert_eq!(calendar.state, BrickState::Done);
    // Introduction et conclusion : pas tenues de citer.
    assert_eq!(record(&host, 1).state, BrickState::Done);
    let doc = host.file("guide-du-balcon.md").unwrap();
    assert!(doc.ends_with(
        "## Sources\n\n- [1] Page A1 — https://a.org/1\n- [3] Page B1 — https://b.org/1\n"
    ));

    // Une section qui ne cite toujours pas reste « à revoir ».
    fn never_cites(req: &Req) -> Option<Reply> {
        direct_fails(req).or_else(|| cited_direct(req))
    }
    let host = research_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, never_cites);
    assert!(matches!(
        run(&host, &model, &web()).await,
        RunEnd::Delivered { .. }
    ));
    let crops = record(&host, 2);
    assert_eq!(crops.state, BrickState::ToReview);
    assert!(
        crops
            .checks
            .iter()
            .any(|c| c.criterion == "uncited" && c.blocking && !c.passed)
    );
    // Aucune source citée : pas de bibliographie.
    assert!(
        !host
            .file("guide-du-balcon.md")
            .unwrap()
            .contains("## Sources")
    );
}

/// Recherche interrompue à chaque requête au modèle et à chaque outil, puis
/// reprise : rien n'est cherché, lu ni demandé deux fois.
#[tokio::test]
async fn an_interrupted_research_resumes_at_each_step() {
    let host = research_host(Autonomy::Ask);
    let reference = FakeModel::new(&host.trace, cited_direct);
    let tools = web();
    assert!(matches!(
        run(&host, &reference, &tools).await,
        RunEnd::Delivered { .. }
    ));
    let (requests, calls) = (reference.calls(), tools.calls());
    let doc = host.file("guide-du-balcon.md").unwrap();
    let approvals = |host: &FakeHost| {
        host.questions()
            .iter()
            .filter(|q| matches!(q, Question::ApproveAction { .. }))
            .count()
    };
    // Interrompu à chaque outil.
    for k in 0..calls.len() {
        let host = research_host(Autonomy::Ask);
        let first = FakeModel::new(&host.trace, cited_direct);
        let cut = web().interrupted_at(k, host.token());
        assert_eq!(
            run(&host, &first, &cut).await,
            RunEnd::Cancelled,
            "outil {k}"
        );
        host.resume();
        let second = FakeModel::new(&host.trace, cited_direct);
        let rest = web();
        assert!(matches!(
            run(&host, &second, &rest).await,
            RunEnd::Delivered { .. }
        ));
        // L'outil interrompu est refait, une fois ; les autres jamais.
        let mut all = cut.calls();
        all.pop();
        all.extend(rest.calls());
        assert_eq!(all, calls, "outil {k}");
        assert_eq!(first.calls() + second.calls(), requests, "outil {k}");
        assert_eq!(approvals(&host), 1, "outil {k} : accord demandé une fois");
        assert_eq!(host.file("guide-du-balcon.md").unwrap(), doc, "outil {k}");
    }
    // Interrompu à chaque requête au modèle.
    for k in 0..requests {
        let host = research_host(Autonomy::Ask);
        let first = FakeModel::new(&host.trace, cited_direct).interrupted_at(k, host.token());
        let before = web();
        assert_eq!(
            run(&host, &first, &before).await,
            RunEnd::Cancelled,
            "requête {k}"
        );
        host.resume();
        let second = FakeModel::new(&host.trace, cited_direct);
        let after = web();
        assert!(matches!(
            run(&host, &second, &after).await,
            RunEnd::Delivered { .. }
        ));
        let mut all = before.calls();
        all.extend(after.calls());
        assert_eq!(all, calls, "requête {k}");
        assert_eq!(first.calls() + second.calls(), requests + 1, "requête {k}");
        assert_eq!(approvals(&host), 1, "requête {k}");
        assert_eq!(host.file("guide-du-balcon.md").unwrap(), doc, "requête {k}");
    }
}

/// Recherche par notes : des pages trop longues pour les consignes sont
/// lues par notes, orientées par la question de la page ; un morceau sans
/// aucun mot de la question n'est pas lu (compté).
#[tokio::test]
async fn long_pages_are_read_by_notes_for_their_question() {
    // ≈ 13 000 caractères par page, deux pages : plus que la place.
    let on_topic = (1..=20)
        .map(|i| {
            format!(
                "Le paragraphe {i} parle de la mesure du contexte. {}",
                filler(100)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    // Un morceau entier hors sujet (mentions légales) à la fin.
    let legal = "Mentions légales, cookies, abonnement, publicité. ".repeat(130);
    let tools = FakeTools::new()
        .results(QUERIES[0], &["https://a.org/1", "https://b.org/1"])
        .page(
            "https://a.org/1",
            "Page A1",
            &format!("{on_topic}\n\n{legal}"),
        )
        .page("https://b.org/1", "Page B1", &on_topic);
    let host = research_host(Autonomy::Autonomous);
    let mut model = FakeModel::new(&host.trace, cited_direct);
    model.context = 16_384;
    assert!(matches!(
        run(&host, &model, &tools).await,
        RunEnd::Delivered { .. }
    ));
    let reads = model.of("notes");
    assert!(!reads.is_empty());
    assert!(reads.iter().all(|r| {
        r.user.contains(
            "This source was found for this question; note first what answers it:\nQue \
             mesure-t-on ? mesure contexte context length benchmark",
        )
    }));
    assert!(
        reads
            .iter()
            .all(|r| !r.passage().contains("Mentions légales"))
    );
    let first = notes_of(&host, 1);
    assert!(first.skipped >= 1, "{}", first.skipped);
    assert_eq!(notes_of(&host, 2).skipped, 0);
    assert!(report(&host).read_by_notes);
    // Le juge reçoit les notes des sources citées par le texte ([1], [2]).
    let judge = &model.of("factJudge")[0].user;
    assert!(judge.contains("<source n=\"1\"") && judge.contains("<source n=\"2\""));
}

/// Le juge de forme n'est pas concerné par les sources ; un essai de garde :
/// la forme refusée mène toujours au plan en analyse de documents.
#[tokio::test]
async fn documents_follow_the_usual_route_when_the_direct_version_fails() {
    let host = documents_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, |req| {
        (req.role == "formJudge" && req.user.contains("\nDOCUMENT TO ASSESS"))
            .then(|| Reply::Json(form(6, &[1])))
    });
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    let plan = &model.of("plan")[0];
    assert!(plan.user.contains("MATERIAL\n") && plan.user.contains(STUDY));
}

// ---------------------------------------------------------------------------
// Corrections de la relecture 114

fn six_questions(req: &Req) -> Option<Reply> {
    if req.role == "questions" {
        let questions: Vec<_> = (0..6)
            .map(|i| json!({"question": format!("Question {i} ?"), "queries": [format!("q{i}")]}))
            .collect();
        return Some(Reply::Json(
            json!({"analysis": "a", "questions": questions}),
        ));
    }
    cited_direct(req)
}

/// Six questions à trois pages lisibles chacune, douze pages au plus : les
/// pages sont lues tour à tour, chaque question a les siennes (deux), au
/// lieu de trois pour les quatre premières et aucune pour les dernières.
#[tokio::test]
async fn every_question_gets_a_page_before_any_gets_a_second() {
    let mut tools = FakeTools::new();
    for i in 0..6 {
        let urls: Vec<String> = ["a", "b", "c"]
            .iter()
            .map(|site| format!("https://q{i}{site}.org/1"))
            .collect();
        let refs: Vec<&str> = urls.iter().map(String::as_str).collect();
        tools = tools.results(&format!("q{i}"), &refs);
        for url in &urls {
            tools = tools.page(
                url,
                &format!("Page {url}"),
                &body(&format!("Texte de {url}.")),
            );
        }
    }
    let host = research_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, six_questions);
    assert!(matches!(
        run(&host, &model, &tools).await,
        RunEnd::Delivered { .. }
    ));
    let reads: Vec<String> = tools
        .calls()
        .into_iter()
        .filter_map(|call| call.strip_prefix("read:").map(str::to_owned))
        .collect();
    let expected: Vec<String> = ["a", "b"]
        .iter()
        .flat_map(|site| (0..6).map(move |i| format!("https://q{i}{site}.org/1")))
        .collect();
    assert_eq!(reads, expected);
    // Douze sources, numérotées dans l'ordre de lecture ; pas une de plus.
    assert_eq!(source_of(&host, 6).name, "Page https://q5a.org/1");
    assert_eq!(source_of(&host, 12).name, "Page https://q5b.org/1");
    assert!(!host.has(StateKey::Source(13)));
    let report = report(&host);
    assert_eq!(
        report.sources.iter().map(|s| s.n).collect::<Vec<_>>(),
        (1..=12).collect::<Vec<u32>>()
    );
}

/// Arrêt du projet pendant la lecture d'une page de la recherche, l'outil
/// rendant un autre code que `cancelled` (délai) : le projet s'arrête, la
/// page n'est pas marquée en échec, et elle est lue à la reprise.
#[tokio::test]
async fn a_page_interrupted_by_the_stop_is_read_again() {
    let host = research_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, cited_direct);
    let cut = web().stopping_at("https://a.org/1", host.token(), "timeout");
    assert_eq!(run(&host, &model, &cut).await, RunEnd::Cancelled);
    assert!(!warned(&host, "pageSkipped"));
    assert!(!host.has(StateKey::Source(1)));
    host.resume();
    let second = FakeModel::new(&host.trace, cited_direct);
    let rest = web();
    assert!(matches!(
        run(&host, &second, &rest).await,
        RunEnd::Delivered { .. }
    ));
    assert_eq!(rest.calls()[0], "read:https://a.org/1");
    assert_eq!(source_of(&host, 1).name, "Page A1");
}

/// Dix notes longues par morceau : plus que le choix du juge (5 000 jetons),
/// moins que la place de la version directe.
fn many_notes(req: &Req) -> Option<Reply> {
    (req.role == "notes").then(|| {
        let notes: Vec<_> = (0..10)
            .map(|i| {
                note(
                    &format!("Note {i} du morceau {} : {}", req.n, filler(72)),
                    "",
                    "",
                    "",
                )
            })
            .collect();
        Reply::Json(json!({ "notes": notes }))
    })
}

/// Version directe par notes : le juge d'exactitude voit les MÊMES notes que
/// le rédacteur (toutes), pas un choix plus étroit.
#[tokio::test]
async fn the_judge_of_the_direct_version_sees_every_note_of_the_writer() {
    let host = reading_host(&long_document(45));
    let model = small_context(&host, many_notes);
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    let direct = &model.of("direct")[0].user;
    let shown = direct.matches("\n- Note ").count();
    assert!(shown >= 40, "{shown}");
    // Plus de notes que le budget d'un juge de partie (15 000 caractères).
    let block: usize = direct
        .lines()
        .filter(|l| l.starts_with("- Note "))
        .map(|l| l.chars().count())
        .sum();
    assert!(block > 16_000, "{block}");
    let judge = &model.of("factJudge")[0].user;
    assert_eq!(judge.matches("\n- Note ").count(), shown);
    let last = format!("- Note 9 du morceau {} :", model.of("notes").len() - 1);
    assert!(direct.contains(&last) && judge.contains(&last), "{last}");
}

fn studies(req: &Req) -> Option<Reply> {
    if req.role == "notes" {
        return Some(Reply::Json(json!({"notes": [note(
            &format!("Fait du passage {}.", req.n),
            "",
            &format!("Banc {}", req.n),
            "2024",
        )]})));
    }
    direct_fails(req)
}

/// Le sommaire du plan liste, par source, toutes les études nommées par les
/// notes (avec leur année).
#[tokio::test]
async fn the_plan_sees_every_study_named_in_the_notes() {
    let host = reading_host(&long_document(45));
    let model = small_context(&host, studies);
    assert!(matches!(
        run(&host, &model, &FakeTools::new()).await,
        RunEnd::Delivered { .. }
    ));
    let plan = &model.of("plan")[0].user;
    assert!(plan.contains("Studies, reports and benchmarks named in the notes of each source"));
    let chunks = model.of("notes").len();
    let listed: Vec<String> = (0..chunks).map(|n| format!("Banc {n} (2024)")).collect();
    assert!(
        plan.contains(&format!("\n[1] {}\n", listed.join("; "))),
        "{plan}"
    );
}

fn engine_words(host: &FakeHost) -> Vec<String> {
    host.events()
        .iter()
        .find_map(|event| match event {
            EventKind::BrickChecks {
                id: 0,
                attempt: 0,
                checks,
            } => Some(
                checks
                    .iter()
                    .filter(|c| c.criterion == "engineWord")
                    .map(|c| c.evidence.clone())
                    .collect(),
            ),
            _ => None,
        })
        .expect("vérifications de la version directe")
}

fn workshop_direct(req: &Req) -> Option<Reply> {
    (req.role == "direct").then(|| {
        Reply::Text(format!(
            "# Guide du balcon\n\n{} Un atelier partagé aide les voisins [1]. Le milieu d'un long \
             contexte est mal relu [2].",
            filler(975)
        ))
    })
}

/// Mots internes : le texte d'une page trouvée ne les permet pas (une seule
/// page qui écrit « atelier » aurait éteint le contrôle) ; la tâche, une
/// pièce jointe de l'utilisateur ou le NOM d'une source les permettent.
#[tokio::test]
async fn the_text_of_a_found_page_does_not_allow_internal_words() {
    let pages = |title: &str| {
        FakeTools::new()
            .results(QUERIES[0], &["https://a.org/1", "https://b.org/1"])
            .page(
                "https://a.org/1",
                title,
                &body("Chaque atelier du quartier composte ses déchets."),
            )
            .page("https://b.org/1", "Page B1", &body("Une autre page."))
    };
    // Le mot n'est que dans le texte d'une page : signalé.
    let host = research_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, workshop_direct);
    assert!(matches!(
        run(&host, &model, &pages("Page A1")).await,
        RunEnd::Delivered { .. }
    ));
    assert_eq!(engine_words(&host), vec!["atelier"]);
    // Dans une pièce jointe de l'utilisateur : permis.
    let host = attach(
        research_host(Autonomy::Autonomous),
        "notes.md",
        "Mon atelier de quartier.",
    );
    let model = FakeModel::new(&host.trace, workshop_direct);
    assert!(matches!(
        run(&host, &model, &pages("Page A1")).await,
        RunEnd::Delivered { .. }
    ));
    assert!(engine_words(&host).is_empty());
    // Dans le nom d'une source : permis.
    let host = research_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, workshop_direct);
    assert!(matches!(
        run(&host, &model, &pages("L'atelier du compost")).await,
        RunEnd::Delivered { .. }
    ));
    assert!(engine_words(&host).is_empty());
}

/// Une page plus longue que la borne de lecture (drapeau `truncated`) :
/// avertissement `pageCut`, gardé au rapport, à la collecte comme en
/// recherche.
#[tokio::test]
async fn a_page_cut_by_the_reading_cap_is_said_in_the_report() {
    let host = collecting_host();
    let tools = collecting_tools().truncated("https://exemple.org/page");
    assert_eq!(collect(&host, &tools).await, None);
    assert!(warned(&host, "pageCut"));
    let model = FakeModel::new(&host.trace, nothing);
    assert!(matches!(
        run(&host, &model, &tools).await,
        RunEnd::Delivered { .. }
    ));
    assert!(report(&host).warnings.contains(&"pageCut".to_owned()));
    assert!(
        host.file(".atelier/rapport.md")
            .unwrap()
            .contains("Une page très longue n'a pas été lue jusqu'au bout")
    );
    // Sans drapeau : rien.
    let host = collecting_host();
    assert_eq!(collect(&host, &collecting_tools()).await, None);
    assert!(!warned(&host, "pageCut"));
    // Recherche.
    let host = research_host(Autonomy::Autonomous);
    let model = FakeModel::new(&host.trace, cited_direct);
    assert!(matches!(
        run(&host, &model, &web().truncated("https://b.org/1")).await,
        RunEnd::Delivered { .. }
    ));
    assert!(report(&host).warnings.contains(&"pageCut".to_owned()));
}
