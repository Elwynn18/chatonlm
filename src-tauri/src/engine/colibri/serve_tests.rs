//! Essais du service par Colibrì SANS le vrai pack : un faux « Python »
//! (ce binaire d'essai, relancé sur le seul essai [`fake_colibri`], ses
//! arguments dans [`ARGS_ENV`] : la ligne de commande appartient à libtest)
//! joue l'outil d'import et le serveur de Colibrì 2.5.0 (`/health` public
//! et détaillé avec la clé, `/v1/chat/completions` en flux à sa façon,
//! erreurs 400 et 429), et note ses arguments et son environnement dans un
//! dossier de traces. Le scénario se lit dans le nom du modèle (qui passe
//! dans le chemin du GGUF et du dossier importé).
//!
//! Unix seulement (signaux, groupe de processus) : le chemin Windows n'est
//! pas essayé (personne n'a de machine).
//!
//! Essai contre le VRAI pack : [`a_real_small_model_is_served_on_the_processor`]
//! (ignoré, voir son en-tête).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

use super::ColibriRuntime;
use super::run;
use crate::engine::tests::{Bench, alive, bench_with, dead, kept, until};
use crate::engine::{Config, EngineError, LoadOptions, ModelState, ServedBy, options};
use crate::inference::{
    self, ChatRequest, ColibriHealth, Endpoint, Event, FinishReason, InferenceError, Message,
    ResponseFormat, Think, Usage,
};

const GIB: u64 = 1024 * 1024 * 1024;

/// Arguments du faux (séparés par U+001F).
const ARGS_ENV: &str = "FAKE_COLIBRI_ARGS";
/// Dossier où le faux note ce qu'il reçoit.
const TRACE_ENV: &str = "FAKE_COLIBRI_TRACE";

/// Faux Python de Colibrì : ignoré, sauf relancé par un essai.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "faux Colibrì lancé par les autres essais"]
async fn fake_colibri() {
    let Ok(joined) = std::env::var(ARGS_ENV) else {
        return;
    };
    let args: Vec<String> = joined.split('\u{1f}').map(str::to_owned).collect();
    std::process::exit(fake(args).await);
}

fn append(path: &Path, line: &str) {
    use std::io::Write;
    let mut file = std::fs::File::options()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{line}").unwrap();
}

/// Le faux : `-B -E -s <script> …` comme le vrai lancement.
async fn fake(args: Vec<String>) -> i32 {
    let trace = PathBuf::from(std::env::var(TRACE_ENV).expect("trace folder"));
    std::fs::create_dir_all(&trace).unwrap();
    assert_eq!(args[..3], ["-B", "-E", "-s"], "{args:?}");
    let script = &args[3];
    if script.ends_with("gguf_import.py") {
        return fake_import(&args, &trace);
    }
    assert!(script.ends_with("coli"), "{script}");
    assert_eq!(args[4], "serve");
    let value = |name: &str| {
        let at = args.iter().position(|arg| arg == name).expect(name);
        args[at + 1].clone()
    };
    let model = value("--model");
    let port: u16 = value("--port").parse().unwrap();
    let gpu = value("--gpu");
    let environment: BTreeMap<String, String> = std::env::vars().collect();
    std::fs::write(
        trace.join(format!("serve-{gpu}.json")),
        json!({ "args": args, "env": environment, "pid": std::process::id(),
            "cwd": std::env::current_dir().unwrap() })
        .to_string(),
    )
    .unwrap();
    append(&trace.join("spawns.log"), &gpu);
    if model.contains("allfail") || (model.contains("gpufail") && gpu == "auto") {
        eprintln!("[VK] qwen36: device lost");
        eprintln!("[gateway] engine load failed: kind=oom not enough memory for the model");
        return 1;
    }
    // Comme le vrai : le port est lié AVANT le chargement, et ne répond
    // qu'après.
    let listener = match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("cannot bind {port}: {error}");
            return 1;
        }
    };
    eprintln!("resident weights loading");
    if model.contains("neverready") {
        // Port lié, connexions acceptées par le système, jamais de réponse :
        // un chargement qui ne finit pas.
        std::future::pending::<()>().await;
    }
    if model.contains("hang") {
        // Sourd à SIGTERM, avec un « moteur » enfant dans son groupe.
        // SAFETY : geste de signal posé avant tout autre fil utile.
        unsafe {
            libc::signal(libc::SIGTERM, libc::SIG_IGN);
        }
        // Jamais attendu : le faux meurt avec lui (groupe tué).
        #[allow(clippy::zombie_processes)]
        let child = std::process::Command::new("sleep")
            .arg("300")
            .spawn()
            .unwrap();
        std::fs::write(trace.join("child.pid"), child.id().to_string()).unwrap();
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    eprintln!("OpenAI-compatible API listening on http://127.0.0.1:{port}/v1");
    let server = FakeServer {
        key: std::env::var("COLI_API_KEY").unwrap_or_default(),
        scenario: model,
        trace,
        down: Default::default(),
    };
    server.serve(listener).await;
    0
}

/// Faux `tools/gguf_import.py <gguf> <dossier> --mode link --no-mtp
/// --no-mmproj`.
fn fake_import(args: &[String], trace: &Path) -> i32 {
    assert_eq!(
        args[6..],
        ["--mode", "link", "--no-mtp", "--no-mmproj"],
        "{args:?}"
    );
    let (gguf, out) = (&args[4], PathBuf::from(&args[5]));
    append(&trace.join("imports.log"), gguf);
    let environment: BTreeMap<String, String> = std::env::vars().collect();
    std::fs::write(
        trace.join("import.json"),
        json!({ "args": args, "env": environment }).to_string(),
    )
    .unwrap();
    println!("[gguf] {gguf}: reading");
    if gguf.contains("importfail") {
        eprintln!("architecture 'weird' is not supported yet");
        return 2;
    }
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("config.json"), r#"{"model_type":"qwen3"}"#).unwrap();
    if gguf.contains("importhalf") {
        // Fini « sans erreur », sans le pointeur.
        return 0;
    }
    std::fs::write(out.join("tokenizer.json"), "{}").unwrap();
    std::fs::write(
        out.join("gguf.json"),
        json!({ "format": "colibri-gguf-v1", "gguf": gguf, "mode": "link", "arch": "qwen3" })
            .to_string(),
    )
    .unwrap();
    println!("ready: coli chat --model {}", out.display());
    0
}

/// Faux serveur HTTP de Colibrì (une connexion = une requête).
#[derive(Clone)]
struct FakeServer {
    key: String,
    /// Chemin du modèle : le scénario.
    scenario: String,
    trace: PathBuf,
    /// Le « moteur » est tombé après le prêt (message « crash » ou
    /// « cutdown ») : comme le vrai serveur, celui-ci reste vivant et
    /// répond 503 `restarting` à `/health`.
    down: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

async fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    let head_end = loop {
        if let Some(at) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break at + 4;
        }
        let read = stream.read(&mut buffer).await.ok()?;
        if read == 0 {
            return None;
        }
        bytes.extend_from_slice(&buffer[..read]);
    };
    let head = String::from_utf8_lossy(&bytes[..head_end]).into_owned();
    let mut lines = head.lines();
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0);
    let mut body = bytes[head_end..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut buffer).await.ok()?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buffer[..read]);
    }
    Some(Request {
        method,
        path,
        headers,
        body,
    })
}

async fn reply(stream: &mut TcpStream, status: &str, extra: &str, body: &Value) {
    let body = body.to_string();
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body.as_bytes()).await;
    let _ = stream.shutdown().await;
}

fn api_error(message: &str, kind: &str, param: Option<&str>, code: &str) -> Value {
    json!({ "error": { "message": message, "type": kind, "param": param, "code": code } })
}

impl FakeServer {
    async fn serve(self, listener: TcpListener) {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let server = self.clone();
            tokio::spawn(async move { server.handle(stream).await });
        }
    }

    async fn handle(&self, mut stream: TcpStream) {
        let Some(request) = read_request(&mut stream).await else {
            return;
        };
        let header = |name: &str| {
            request
                .headers
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        };
        let authed = self.key.is_empty()
            || header("authorization").is_some_and(|value| value == format!("Bearer {}", self.key));
        append(
            &self.trace.join("requests.log"),
            &json!({ "method": request.method, "path": request.path,
                "origin": header("origin"), "authed": authed })
            .to_string(),
        );
        if request.path == "/health" {
            let down = self.down.load(std::sync::atomic::Ordering::SeqCst);
            if down || self.scenario.contains("enginedown") {
                return reply(
                    &mut stream,
                    "503 Service Unavailable",
                    "Retry-After: 5\r\n",
                    &json!({ "status": "restarting" }),
                )
                .await;
            }
            // Public : sans clé, rien de plus que l'état.
            let body = if authed || self.scenario.contains("nokey") {
                json!({ "status": "ok", "arch": "qwen36", "engine_restarts": 0,
                    "thinking_default": true })
            } else {
                json!({ "status": "ok" })
            };
            return reply(&mut stream, "200 OK", "", &body).await;
        }
        if !authed {
            return reply(
                &mut stream,
                "401 Unauthorized",
                "",
                &api_error(
                    "Invalid or missing API key.",
                    "authentication_error",
                    None,
                    "invalid_api_key",
                ),
            )
            .await;
        }
        if request.method != "POST" || request.path != "/v1/chat/completions" {
            return reply(
                &mut stream,
                "404 Not Found",
                "",
                &api_error("Unknown path.", "invalid_request_error", None, "not_found"),
            )
            .await;
        }
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        std::fs::write(self.trace.join("chat.json"), body.to_string()).unwrap();
        let asked = body["messages"]
            .as_array()
            .and_then(|messages| messages.last())
            .and_then(|message| message["content"].as_str())
            .unwrap_or_default()
            .to_owned();
        if asked.contains("context") {
            return reply(
                &mut stream,
                "400 Bad Request",
                "",
                &api_error(
                    "This model's maximum context length is 4096 tokens.",
                    "invalid_request_error",
                    Some("messages"),
                    "context_length_exceeded",
                ),
            )
            .await;
        }
        if asked.contains("crash") {
            // Le moteur meurt : 503 à la requête, puis à `/health`.
            self.down.store(true, std::sync::atomic::Ordering::SeqCst);
            return reply(
                &mut stream,
                "503 Service Unavailable",
                "Retry-After: 5\r\n",
                &api_error(
                    "The engine is restarting.",
                    "server_error",
                    None,
                    "engine_restarting",
                ),
            )
            .await;
        }
        if asked.contains("cutdown") {
            // Le moteur meurt en pleine réponse : le flux est coupé (« cut »).
            self.down.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        if asked.contains("busy") {
            return reply(
                &mut stream,
                "429 Too Many Requests",
                "Retry-After: 2\r\n",
                &api_error(
                    "The request queue is full.",
                    "rate_limit_error",
                    None,
                    "queue_full",
                ),
            )
            .await;
        }
        let chunk = |delta: Value, finish: Value| {
            format!(
                "data: {}\n\n",
                json!({ "id": "chatcmpl-1", "object": "chat.completion.chunk",
                    "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] })
            )
        };
        let mut events = vec![
            chunk(json!({ "role": "assistant", "content": "" }), Value::Null),
            // Entretien : commentaire de la file, puis delta vide.
            ": waiting in the queue\n\n".to_owned(),
            chunk(json!({}), Value::Null),
        ];
        if body["enable_thinking"] == true {
            events.push(chunk(json!({ "reasoning_content": "hm" }), Value::Null));
        }
        events.push(chunk(json!({ "content": "Bonjour" }), Value::Null));
        if !asked.contains("cut") {
            events.push(chunk(json!({ "content": " !" }), Value::Null));
            events.push(chunk(json!({}), json!("stop")));
            events.push(format!(
                "data: {}\n\n",
                json!({ "id": "chatcmpl-1", "choices": [],
                    "usage": { "prompt_tokens": 12, "completion_tokens": 3, "total_tokens": 15,
                        "prompt_tokens_details": { "cached_tokens": 4 } } })
            ));
            if !asked.contains("nodone") {
                events.push("data: [DONE]\n\n".to_owned());
            }
        }
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(head.as_bytes()).await;
        for event in events {
            let _ = stream.write_all(event.as_bytes()).await;
            let _ = stream.flush().await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let _ = stream.shutdown().await;
    }
}

/// Règle le moteur d'essai pour lancer le faux Colibrì ; rend le dossier
/// des traces. `force` : tout modèle d'une architecture servie y va.
pub(crate) fn fake_settings(config: &mut Config, force: bool) -> PathBuf {
    let data = config.logs.parent().unwrap().to_path_buf();
    let trace = data.join("colibri-trace");
    let root = config.colibri.pack.root().to_path_buf();
    config.colibri.runtime = Some(ColibriRuntime {
        version: "2.5.0".into(),
        python: std::env::current_exe().unwrap(),
        coli: root.join("2.5.0/terminal/app/coli"),
        engine_dir: root.join("2.5.0/engine"),
        shaders_dir: root.join("2.5.0/engine/shaders"),
    });
    config.colibri.prefix_args = [
        "engine::colibri::serve_tests::fake_colibri",
        "--exact",
        "--ignored",
        "--nocapture",
        "--test-threads=1",
    ]
    .map(OsString::from)
    .to_vec();
    config.colibri.args_in_env = Some(ARGS_ENV.into());
    config.colibri.extra_env = vec![(TRACE_ENV.into(), trace.clone().into_os_string())];
    config.colibri.force = force;
    config.colibri.stop_grace = Duration::from_secs(2);
    trace
}

fn colibri_bench() -> (Bench, PathBuf) {
    let mut trace = PathBuf::new();
    let bench = bench_with(|config| trace = fake_settings(config, true));
    (bench, trace)
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap_or_else(|_| panic!("{}", path.display())))
        .unwrap()
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Réponse entière d'un flux : (réflexion, texte, fin).
async fn collect(
    endpoint: &Endpoint,
    request: &ChatRequest,
) -> Result<(String, String, Event), InferenceError> {
    let mut stream = inference::chat_stream(endpoint, request, CancellationToken::new()).await?;
    let (mut reasoning, mut content) = (String::new(), String::new());
    while let Some(event) = stream.next().await {
        match event? {
            Event::Reasoning(text) => reasoning.push_str(&text),
            Event::Content(text) => content.push_str(&text),
            Event::ToolCalls(_) => {}
            done @ Event::Done { .. } => return Ok((reasoning, content, done)),
        }
    }
    panic!("the stream ended without Done nor error");
}

fn ask(text: &str) -> ChatRequest {
    let mut request = ChatRequest::new(vec![Message::user(text)]);
    request.think = Think::Off;
    request
}

/// Le chemin entier : importé, lancé dans un environnement qui n'hérite de
/// RIEN, prêt, une conversation dans son dialecte, arrêté poliment ; le
/// modèle est un modèle du moteur comme les autres, gardé 30 minutes.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_is_imported_served_and_stopped_by_colibri() {
    // Variable de l'essai lui-même (posée par cargo), qui ne doit jamais
    // arriver jusqu'à Colibrì.
    const INHERITED: &str = "CARGO_MANIFEST_DIR";
    assert!(std::env::var_os(INHERITED).is_some(), "set by cargo test");
    let (bench, trace) = colibri_bench();
    let id = bench.install("simple", 5 * GIB);
    let options = LoadOptions {
        ctx: Some(4096),
        ..LoadOptions::default()
    };
    let lease = bench.engine.ensure(&id, options).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::Colibri);
    assert_eq!(lease.endpoint.dialect, inference::Dialect::Colibri);
    assert_eq!(lease.ctx, 4096);
    assert!(!lease.cpu_fallback);
    let shown = bench.engine.running();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].served_by, ServedBy::Colibri);
    assert_eq!(shown[0].state, ModelState::Ready);
    assert!(shown[0].in_use && !shown[0].cpu_only);
    // Mémoire affichée : la taille du fichier, faute de mesure.
    assert_eq!(shown[0].size_bytes, 5 * GIB);

    // Import : dossier sous les données, marque de l'app, pointeur.
    let data = bench.data();
    let import = data
        .join("engine/colibri/models")
        .join(super::import::dir_name(&id));
    assert!(import.join(super::import::MARKER).is_file());
    assert_eq!(
        read_json(&import.join("gguf.json"))["gguf"],
        bench.model_path(&id).to_string_lossy().as_ref()
    );
    assert_eq!(lines(&trace.join("imports.log")).len(), 1);

    // Arguments reçus : ceux du contrat, avec le dossier importé.
    let seen = read_json(&trace.join("serve-auto.json"));
    let args: Vec<String> = serde_json::from_value(seen["args"].clone()).unwrap();
    let port = lease.endpoint.base_url.rsplit(':').next().unwrap();
    let expected: Vec<String> = [
        "-B",
        "-E",
        "-s",
        &data
            .join("engine/colibri/2.5.0/terminal/app/coli")
            .to_string_lossy(),
        "serve",
        "--model",
        &import.to_string_lossy(),
        "--host",
        "127.0.0.1",
        "--port",
        port,
        "--ctx",
        "4096",
        "--auto-tier",
        "--gpu",
        "auto",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect();
    assert_eq!(args, expected);
    assert!(!args.iter().any(|arg| arg.contains(&lease.endpoint.api_key)));
    assert_eq!(
        seen["cwd"],
        data.join("engine/colibri/run").to_string_lossy().as_ref()
    );

    // Environnement REÇU par le processus : exactement celui du contrat
    // (plus les deux variables du faux), rien d'hérité de l'app.
    let env: BTreeMap<String, String> = serde_json::from_value(seen["env"].clone()).unwrap();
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
            ARGS_ENV,
            TRACE_ENV,
            "HOME",
            "KVSAVE",
            "LANG",
            "PATH",
            "PYTHONDONTWRITEBYTECODE",
            "PYTHONNOUSERSITE",
            "TMPDIR",
            "XDG_CACHE_HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
        ]
    );
    assert_eq!(env["COLI_API_KEY"], lease.endpoint.api_key);
    let run_dir = data.join("engine/colibri/run");
    for name in [
        "HOME",
        "TMPDIR",
        "XDG_CACHE_HOME",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "COLI_SETUP_HOME",
    ] {
        let dir = PathBuf::from(&env[name]);
        assert!(dir.starts_with(&run_dir), "{name} = {}", dir.display());
        assert!(dir.is_dir(), "{name} exists");
    }
    assert_eq!(
        env["COLI_EVENT_LOG"],
        data.join("logs/colibri-gpu.log").to_string_lossy()
    );
    assert!(!env.contains_key(INHERITED));
    // L'import n'a pas de clé, et n'hérite de rien non plus.
    let imported = read_json(&trace.join("import.json"));
    let import_env: BTreeMap<String, String> =
        serde_json::from_value(imported["env"].clone()).unwrap();
    assert!(!import_env.contains_key("COLI_API_KEY"));
    assert_eq!(import_env.len(), env.len() - 1);
    assert!(!import_env.contains_key(INHERITED));

    // Journal du serveur : ses sorties, copiées sous les données.
    let log = data.join("logs").join(run::log_name(&id));
    assert!(
        until(Duration::from_secs(2), || {
            std::fs::read_to_string(&log).is_ok_and(|text| text.contains("listening on"))
        })
        .await
    );
    assert!(
        std::fs::read_to_string(data.join("logs").join(run::IMPORT_LOG))
            .unwrap()
            .contains("ready: coli chat")
    );

    // Une conversation, par le client de l'app.
    let (reasoning, content, done) = collect(&lease.endpoint, &ask("bonjour")).await.unwrap();
    assert_eq!((reasoning.as_str(), content.as_str()), ("", "Bonjour !"));
    assert_eq!(
        done,
        Event::Done {
            finish_reason: FinishReason::Stop,
            usage: Some(Usage {
                prompt: 12,
                completion: 3,
                cached: 4
            }),
            // Colibrì n'a pas de champ `timings` : les jetons viennent de
            // `usage`.
            timings: None,
        }
    );
    let sent = read_json(&trace.join("chat.json"));
    assert_eq!(sent["enable_thinking"], false);
    assert!(sent.get("chat_template_kwargs").is_none());
    assert_eq!(sent["stream_options"], json!({ "include_usage": true }));
    // Avec la réflexion demandée.
    let mut thinking = ask("bonjour");
    thinking.think = Think::On;
    let (reasoning, _, _) = collect(&lease.endpoint, &thinking).await.unwrap();
    assert_eq!(reasoning, "hm");
    let sent = read_json(&trace.join("chat.json"));
    assert_eq!(
        (
            sent["enable_thinking"].clone(),
            sent["reasoning_effort"].clone()
        ),
        (json!(true), json!("high"))
    );
    // Clé en `Authorization: Bearer`, jamais d'en-tête `Origin`.
    let requests: Vec<Value> = lines(&trace.join("requests.log"))
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let chats: Vec<&Value> = requests
        .iter()
        .filter(|request| request["path"] == "/v1/chat/completions")
        .collect();
    assert_eq!(chats.len(), 2);
    for request in &requests {
        assert!(request["origin"].is_null(), "{request}");
    }
    assert!(chats.iter().all(|request| request["authed"] == true));

    // Lâché : 30 minutes de garde par défaut (réglage laissé au défaut).
    let pid = bench.engine.pid_of(&id).unwrap();
    drop(lease);
    let left = bench.engine.running()[0].expires_at.unwrap() - crate::store::now_ms();
    assert!(
        (29 * 60_000..=30 * 60_000).contains(&left),
        "expires in {left} ms"
    );
    assert_eq!(options::DISK_KEEP_ALIVE, Duration::from_secs(1800));

    // Déchargé : demandé poliment (SIGTERM), fini bien avant le délai de
    // grâce (2 s ici) après lequel le groupe serait tué.
    let started = Instant::now();
    bench.engine.unload(&id).await;
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "{:?}",
        started.elapsed()
    );
    assert!(dead(pid).await);
    assert!(bench.engine.running().is_empty());
}

/// Un serveur sourd à la demande d'arrêt est tué avec TOUT son groupe (son
/// moteur est son enfant) une fois le délai de grâce passé : aucun orphelin.
#[tokio::test(flavor = "multi_thread")]
async fn a_deaf_server_is_killed_with_its_whole_group() {
    let (bench, trace) = colibri_bench();
    let id = bench.install("hang", GIB);
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    let pid = bench.engine.pid_of(&id).unwrap();
    let child: u32 = std::fs::read_to_string(trace.join("child.pid"))
        .unwrap()
        .parse()
        .unwrap();
    assert!(alive(pid) && alive(child));
    drop(lease);
    let started = Instant::now();
    bench.engine.unload(&id).await;
    let took = started.elapsed();
    // Attendu poliment tout le délai (2 s), puis tué.
    assert!(took >= Duration::from_millis(1900), "{took:?}");
    assert!(took < Duration::from_secs(6), "{took:?}");
    assert!(dead(pid).await, "the server");
    assert!(dead(child).await, "its engine");
}

/// Fin de l'app : l'attente polie est ramenée au délai d'arrêt ordinaire,
/// puis le groupe est tué.
#[tokio::test(flavor = "multi_thread")]
async fn at_exit_a_deaf_server_does_not_hold_the_app() {
    let mut trace = PathBuf::new();
    let bench = bench_with(|config| {
        trace = fake_settings(config, true);
        config.colibri.stop_grace = Duration::from_secs(45);
    });
    let id = bench.install("hang", GIB);
    drop(bench.engine.ensure(&id, kept()).await.unwrap());
    let pid = bench.engine.pid_of(&id).unwrap();
    let child: u32 = std::fs::read_to_string(trace.join("child.pid"))
        .unwrap()
        .parse()
        .unwrap();
    let started = Instant::now();
    bench.engine.shutdown().await;
    // Délai d'arrêt du banc : 2 s, puis la mort du groupe.
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "{:?}",
        started.elapsed()
    );
    assert!(dead(pid).await && dead(child).await);
    assert!(matches!(
        bench.engine.ensure(&id, kept()).await,
        Err(EngineError::Closed)
    ));
}

/// Exclusion : jamais un modèle de Colibrì et un modèle de llama-server en
/// même temps ; celui qui sert est attendu, jamais coupé.
#[tokio::test(flavor = "multi_thread")]
async fn colibri_and_llama_server_never_run_together() {
    let (bench, _trace) = colibri_bench();
    let llama = bench.install("simple", GIB);
    bench.set_arch(&llama, "llama");
    let other = bench.install("other", GIB);
    bench.set_arch(&other, "gemma3");
    let big = bench.install("big", 5 * GIB);
    // Deux modèles de llama-server cohabitent.
    drop(bench.engine.ensure(&llama, kept()).await.unwrap());
    drop(bench.engine.ensure(&other, kept()).await.unwrap());
    let (llama_pid, other_pid) = (
        bench.engine.pid_of(&llama).unwrap(),
        bench.engine.pid_of(&other).unwrap(),
    );
    assert_eq!(bench.engine.running().len(), 2);
    // Colibrì arrive : tous les modèles de llama-server sortent d'abord.
    let lease = bench.engine.ensure(&big, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::Colibri);
    let running = bench.engine.running();
    assert_eq!(running.len(), 1);
    assert_eq!(running[0].id, big);
    assert!(dead(llama_pid).await && dead(other_pid).await);
    let big_pid = bench.engine.pid_of(&big).unwrap();

    // Un modèle de llama-server demandé pendant que Colibrì sert : il
    // attend la fin de la requête, sans la couper.
    let engine = bench.engine.clone();
    let wanted = llama.clone();
    let loading = tokio::spawn(async move { engine.ensure(&wanted, kept()).await });
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(!loading.is_finished(), "waits for the busy model");
    assert!(alive(big_pid), "the busy model is not stopped");
    assert!(
        bench.engine.pid_of(&llama).is_none(),
        "nothing launched yet"
    );
    let (_, content, _) = collect(&lease.endpoint, &ask("bonjour")).await.unwrap();
    assert_eq!(content, "Bonjour !");
    drop(lease);
    let served = loading.await.unwrap().unwrap();
    assert_eq!(served.served_by, ServedBy::LlamaCpp);
    assert!(dead(big_pid).await, "Colibrì left before llama-server");
    let running = bench.engine.running();
    assert_eq!(running.len(), 1);
    assert_eq!(running[0].id, llama);

    // Et dans l'autre sens : Colibrì attend le modèle de llama-server tenu.
    let engine = bench.engine.clone();
    let wanted = big.clone();
    let loading = tokio::spawn(async move { engine.ensure(&wanted, kept()).await });
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(!loading.is_finished());
    assert_eq!(
        lines(&bench.data().join("colibri-trace/spawns.log")).len(),
        1,
        "no second Colibrì server while llama-server answers"
    );
    drop(served);
    let again = loading.await.unwrap().unwrap();
    assert_eq!(again.served_by, ServedBy::Colibri);
    assert_eq!(bench.engine.running().len(), 1);
    bench.engine.shutdown().await;
}

/// La carte échoue : UN nouvel essai sur le processeur (`--gpu none`), noté
/// comme un repli ; le lancement suivant y va directement.
#[tokio::test(flavor = "multi_thread")]
async fn a_failure_on_the_card_is_retried_once_on_the_processor() {
    let (bench, trace) = colibri_bench();
    let id = bench.install("gpufail", GIB);
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::Colibri);
    assert!(lease.cpu_fallback);
    let shown = &bench.engine.running()[0];
    assert!(shown.cpu_fallback && shown.cpu_only);
    assert!(shown.notice.is_some());
    assert_eq!(shown.vram_bytes, 0);
    assert_eq!(lines(&trace.join("spawns.log")), ["auto", "none"]);
    let none = read_json(&trace.join("serve-none.json"));
    let args: Vec<String> = serde_json::from_value(none["args"].clone()).unwrap();
    assert_eq!(args[args.len() - 2..], ["--gpu", "none"]);
    // Le journal du premier essai est gardé en `.1`.
    let old = bench
        .logs()
        .join(run::log_name(&id))
        .with_extension("log.1");
    assert!(
        std::fs::read_to_string(old)
            .unwrap()
            .contains("device lost")
    );
    assert!(bench.engine.colibri_failures().is_empty(), "not a failure");
    // Relancé : directement sur le processeur, sans réimport.
    drop(lease);
    bench.engine.unload(&id).await;
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert!(lease.cpu_fallback);
    assert_eq!(lines(&trace.join("spawns.log")), ["auto", "none", "none"]);
    assert_eq!(lines(&trace.join("imports.log")).len(), 1);
    bench.engine.shutdown().await;
}

/// Colibrì échoue aussi sur le processeur : llama-server sert le modèle,
/// la raison est gardée, et les lancements suivants ne réessaient plus
/// Colibrì de la session.
#[tokio::test(flavor = "multi_thread")]
async fn when_colibri_fails_llama_server_serves_the_model() {
    let (bench, trace) = colibri_bench();
    let id = bench.install("allfail", GIB);
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    assert_eq!(lease.endpoint.dialect, inference::Dialect::LlamaServer);
    // Le repli de Colibrì sur le processeur ne vaut pas pour llama-server.
    assert!(!lease.cpu_fallback);
    let shown = &bench.engine.running()[0];
    assert_eq!(shown.served_by, ServedBy::LlamaCpp);
    assert!(!shown.cpu_only);
    assert_eq!(
        shown.notice.as_deref(),
        Some(crate::i18n::t!("engine.colibriFallback").as_str())
    );
    assert!(shown.gpu_layers.is_some(), "memory read from llama's log");
    let failures = bench.engine.colibri_failures();
    assert_eq!(failures.len(), 1);
    assert_eq!(
        (failures[0].model.as_str(), failures[0].code),
        (id.as_str(), "died")
    );
    assert!(
        failures[0].detail.contains("engine load failed"),
        "{}",
        failures[0].detail
    );
    assert_eq!(lines(&trace.join("spawns.log")), ["auto", "none"]);
    // Les deux moteurs ont leur journal.
    assert!(bench.log_of(&id).is_file());
    assert!(bench.logs().join(run::log_name(&id)).is_file());
    // Relancé : llama-server tout de suite.
    drop(lease);
    bench.engine.unload(&id).await;
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    assert_eq!(lines(&trace.join("spawns.log")).len(), 2);
    // Échecs oubliés (pack réactivé) : Colibrì est réessayé.
    drop(lease);
    bench.engine.unload(&id).await;
    bench.engine.colibri_reset();
    assert!(bench.engine.colibri_failures().is_empty());
    drop(bench.engine.ensure(&id, kept()).await.unwrap());
    assert_eq!(lines(&trace.join("spawns.log")).len(), 4);
    assert_eq!(bench.engine.colibri_failures().len(), 1);
    bench.engine.shutdown().await;
}

/// 503 de `/health` (moteur mort que le serveur relancerait sans fin) : un
/// plantage, pas un chargement ; le serveur est arrêté.
#[tokio::test(flavor = "multi_thread")]
async fn a_restarting_engine_is_a_failure() {
    let (bench, trace) = colibri_bench();
    let id = bench.install("enginedown", GIB);
    let started = Instant::now();
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    // Bien avant le délai du prêt (30 s dans le banc).
    assert!(started.elapsed() < Duration::from_secs(15));
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    let failures = bench.engine.colibri_failures();
    assert_eq!(failures[0].code, "engineDown");
    for gpu in ["auto", "none"] {
        let pid = read_json(&trace.join(format!("serve-{gpu}.json")))["pid"]
            .as_u64()
            .unwrap() as u32;
        assert!(dead(pid).await, "{gpu}");
    }
    bench.engine.shutdown().await;
}

/// Un serveur qui montre ses détails SANS clé n'est pas le nôtre (n'importe
/// quel programme répondrait ainsi) : refusé. La carte n'y est pour rien :
/// d'autres ports sont essayés SUR LA CARTE (jamais le processeur), puis
/// llama-server sert le modèle ; la carte n'est pas tenue pour en échec.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_our_key_is_not_ours() {
    let (bench, trace) = colibri_bench();
    let id = bench.install("nokey", GIB);
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    assert_eq!(bench.engine.colibri_failures()[0].code, "notOurs");
    // Le premier essai, puis deux autres ports, tous sur la carte.
    assert_eq!(lines(&trace.join("spawns.log")), ["auto", "auto", "auto"]);
    assert!(!bench.engine.colibri_card_failed(&id));
    drop(lease);
    bench.engine.shutdown().await;
}

/// De la VRAM rendue par le reste de l'app (assez pour compter) fait
/// réessayer la carte à un modèle que Colibrì avait replié sur le
/// processeur ; trop peu : il reste sur le processeur.
#[tokio::test(flavor = "multi_thread")]
async fn freed_card_memory_lets_colibri_try_the_card_again() {
    let (bench, trace) = colibri_bench();
    let id = bench.install("gpufail", GIB);
    drop(bench.engine.ensure(&id, kept()).await.unwrap());
    bench.engine.unload(&id).await;
    assert_eq!(lines(&trace.join("spawns.log")), ["auto", "none"]);
    assert!(bench.engine.colibri_card_failed(&id));
    // Moins d'un Gio rendu : pas de nouvel essai sur la carte.
    bench.engine.gpu_freed(Some(GIB / 2));
    drop(bench.engine.ensure(&id, kept()).await.unwrap());
    bench.engine.unload(&id).await;
    assert_eq!(lines(&trace.join("spawns.log")), ["auto", "none", "none"]);
    // Assez rendu : la carte est réessayée (elle échoue encore ici).
    bench.engine.gpu_freed(Some(2 * GIB));
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert_eq!(
        lines(&trace.join("spawns.log")),
        ["auto", "none", "none", "auto", "none"]
    );
    assert!(lease.cpu_fallback);
    drop(lease);
    bench.engine.shutdown().await;
}

/// Choisir le moteur d'un modèle oublie SON échec de Colibrì et SON échec
/// de carte, pas ceux des autres modèles.
#[tokio::test(flavor = "multi_thread")]
async fn forgetting_the_failures_of_one_model_leaves_the_others() {
    let (bench, trace) = colibri_bench();
    let failed = bench.install("allfail", GIB);
    let other = bench.install("allfail-other", GIB);
    for id in [&failed, &other] {
        drop(bench.engine.ensure(id, kept()).await.unwrap());
        bench.engine.unload(id).await;
    }
    assert_eq!(bench.engine.colibri_failures().len(), 2);
    assert_eq!(lines(&trace.join("spawns.log")).len(), 4);
    bench.engine.colibri_forget(&failed);
    let left = bench.engine.colibri_failures();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].model, other);
    // L'autre reste à llama-server, sans nouvel essai de Colibrì.
    let lease = bench.engine.ensure(&other, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    drop(lease);
    bench.engine.unload(&other).await;
    assert_eq!(lines(&trace.join("spawns.log")).len(), 4);
    // Celui qui est oublié repart de zéro : la carte, puis le processeur.
    drop(bench.engine.ensure(&failed, kept()).await.unwrap());
    assert_eq!(
        lines(&trace.join("spawns.log"))[4..],
        ["auto".to_owned(), "none".to_owned()]
    );
    bench.engine.shutdown().await;
}

/// Délai du prêt dépassé : l'erreur est rendue à la demande en cours, et
/// l'échec est noté pour la session (les demandes suivantes vont à
/// llama-server au lieu de refaire toute l'attente).
#[tokio::test(flavor = "multi_thread")]
async fn a_ready_timeout_is_remembered_for_the_session() {
    let mut trace = PathBuf::new();
    let bench = bench_with(|config| {
        trace = fake_settings(config, true);
        config.timing.ready_timeout = Duration::from_secs(1);
    });
    let id = bench.install("neverready", GIB);
    let error = bench.engine.ensure(&id, kept()).await.unwrap_err();
    assert_eq!(error, EngineError::NotReady(1));
    assert!(bench.engine.running().is_empty());
    let pid = read_json(&trace.join("serve-auto.json"))["pid"]
        .as_u64()
        .unwrap() as u32;
    assert!(
        dead(pid).await,
        "the server that never got ready is stopped"
    );
    let failures = bench.engine.colibri_failures();
    assert_eq!(failures.len(), 1);
    assert_eq!(
        (failures[0].model.as_str(), failures[0].code),
        (id.as_str(), "readyTimeout")
    );
    assert!(
        failures[0].detail.contains("resident weights loading"),
        "{}",
        failures[0].detail
    );
    // La demande suivante : llama-server, sans nouveau serveur de Colibrì.
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    assert_eq!(lines(&trace.join("spawns.log")), ["auto"]);
    drop(lease);
    bench.engine.shutdown().await;
}

/// Moteur de Colibrì mort APRÈS le prêt : son serveur reste vivant et
/// répond 503. La requête qui échoue fait sonder `/health` ; moteur tombé,
/// le modèle est arrêté (serveur stoppé, liste refaite), sans échec noté ni
/// relance : la demande suivante le relance par Colibrì. Un flux coupé
/// alors que le serveur va bien ne touche à rien.
#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_dies_after_ready_unloads_the_model() {
    let (bench, trace) = colibri_bench();
    let id = bench.install("simple", GIB);
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    let pid = bench.engine.pid_of(&id).unwrap();
    // Flux coupé, serveur sain : vérifié, rien n'est arrêté.
    let cut = collect(&lease.endpoint, &ask("cut")).await.unwrap_err();
    assert!(matches!(cut, InferenceError::Interrupted(_)), "{cut:?}");
    assert!(!lease.failure_probe(&cut).expect("a probe").await);
    assert!(alive(pid));
    assert_eq!(bench.engine.running().len(), 1);
    // Une erreur qui ne vient pas du moteur : rien à vérifier.
    assert!(lease.failure_probe(&InferenceError::Busy).is_none());
    assert!(
        lease
            .failure_probe(&InferenceError::ContextExceeded {
                n_prompt_tokens: None,
                n_ctx: None
            })
            .is_none()
    );
    // Le moteur meurt : 503 à la requête, le serveur toujours vivant.
    let down = collect(&lease.endpoint, &ask("crash")).await.unwrap_err();
    assert!(
        matches!(down, InferenceError::Http { status: 503, .. }),
        "{down:?}"
    );
    assert!(alive(pid), "the server outlives its engine");
    assert_eq!(bench.engine.running().len(), 1, "still shown as ready");
    assert!(lease.failure_probe(&down).expect("a probe").await);
    assert!(bench.engine.running().is_empty());
    assert!(dead(pid).await, "the server is stopped");
    // Une panne, pas un déchargement demandé ; aucun échec de session.
    assert!(!lease.unloaded());
    assert!(bench.engine.colibri_failures().is_empty());
    // Déjà retiré : une seconde vérification ne fait rien, et rien n'a
    // été relancé de lui-même.
    assert!(!lease.failure_probe(&down).expect("a probe").await);
    assert_eq!(lines(&trace.join("spawns.log")).len(), 1);
    drop(lease);
    // La demande suivante relance proprement, par Colibrì.
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::Colibri);
    assert_ne!(bench.engine.pid_of(&id), Some(pid));
    let (_, content, _) = collect(&lease.endpoint, &ask("bonjour")).await.unwrap();
    assert_eq!(content, "Bonjour !");
    drop(lease);
    bench.engine.shutdown().await;
}

/// Le même, par le chemin de la conversation : l'erreur classée par la
/// session (`Session::error`) lance la vérification d'elle-même, que le
/// flux soit coupé en route ou refusé d'emblée ; un modèle de llama-server
/// n'est jamais vérifié ainsi.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_conversation_request_checks_the_server_of_colibri() {
    use crate::llm::{LlmError, OpenOptions};
    let id = "test/big-GGUF:Q4_K_M";
    let bench = crate::llm::testing::FakeBench::with_config(&[(id, "simple")], |config| {
        fake_settings(config, true);
    });
    let never = CancellationToken::new();
    let conversation = OpenOptions {
        conversation: true,
        keep_alive: Some(crate::engine::KeepAlive::Forever),
        ..OpenOptions::default()
    };
    let open = async || {
        bench
            .access
            .open(id, conversation, &never, &|| {})
            .await
            .unwrap()
    };
    // Flux coupé en pleine réponse, moteur tombé.
    let session = open().await;
    let mut stream = crate::llm::chat_stream(&session, &ask("cutdown"), never.clone())
        .await
        .unwrap();
    let error = loop {
        match stream.next().await.expect("an error ends the stream") {
            Ok(_) => {}
            Err(error) => break session.error(error),
        }
    };
    assert!(
        matches!(error, LlmError::Inference(InferenceError::Interrupted(_))),
        "{error:?}"
    );
    assert!(
        until(Duration::from_secs(10), || bench
            .engine()
            .running()
            .is_empty())
        .await,
        "the model is unloaded once its engine is seen down"
    );
    drop(stream);
    drop(session);
    // Relancé à la demande suivante ; refus d'emblée (503) cette fois.
    let session = open().await;
    assert_eq!(bench.engine().running().len(), 1);
    let refused = crate::llm::chat_stream(&session, &ask("crash"), never.clone())
        .await
        .err()
        .expect("a refusal");
    assert!(
        matches!(
            refused,
            LlmError::Inference(InferenceError::Http { status: 503, .. })
        ),
        "{refused:?}"
    );
    assert!(
        until(Duration::from_secs(10), || bench
            .engine()
            .running()
            .is_empty())
        .await
    );
    assert!(bench.engine().colibri_failures().is_empty());
    drop(session);
    bench.shutdown().await;
}

/// Import : repris tant que le fichier ne change pas, refait s'il change ;
/// un échec ou un import laissé à moitié ne laisse rien et passe la main à
/// llama-server avec son code.
#[tokio::test(flavor = "multi_thread")]
async fn the_import_is_reused_redone_and_cleaned() {
    let (bench, trace) = colibri_bench();
    let id = bench.install("simple", GIB);
    let models = bench.data().join("engine/colibri/models");
    for _ in 0..2 {
        drop(bench.engine.ensure(&id, kept()).await.unwrap());
        bench.engine.unload(&id).await;
    }
    assert_eq!(lines(&trace.join("imports.log")).len(), 1, "reused");
    // Le fichier change (taille) : réimporté, au même endroit.
    std::fs::write(bench.model_path(&id), b"GGUF-another-file").unwrap();
    drop(bench.engine.ensure(&id, kept()).await.unwrap());
    bench.engine.unload(&id).await;
    assert_eq!(lines(&trace.join("imports.log")).len(), 2, "redone");
    assert_eq!(std::fs::read_dir(&models).unwrap().count(), 1);
    // Un import à moitié (sans la marque) est effacé et refait.
    let import = models.join(super::import::dir_name(&id));
    std::fs::remove_file(import.join(super::import::MARKER)).unwrap();
    std::fs::write(import.join("leftover"), b"x").unwrap();
    drop(bench.engine.ensure(&id, kept()).await.unwrap());
    bench.engine.unload(&id).await;
    assert_eq!(lines(&trace.join("imports.log")).len(), 3);
    assert!(!import.join("leftover").exists(), "the old folder is gone");

    // Échec de l'outil : rien ne reste, llama-server sert, code gardé.
    let failing = bench.install("importfail", GIB);
    let lease = bench.engine.ensure(&failing, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    let failure = bench
        .engine
        .colibri_failures()
        .into_iter()
        .find(|failure| failure.model == failing)
        .unwrap();
    assert_eq!(failure.code, "importFailed");
    assert!(
        failure.detail.contains("not supported"),
        "{}",
        failure.detail
    );
    assert!(!models.join(super::import::dir_name(&failing)).exists());
    drop(lease);
    // Outil fini sans erreur mais dossier incomplet.
    let half = bench.install("importhalf", GIB);
    let lease = bench.engine.ensure(&half, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    let failure = bench
        .engine
        .colibri_failures()
        .into_iter()
        .find(|failure| failure.model == half)
        .unwrap();
    assert_eq!(failure.code, "importIncomplete");
    assert!(!models.join(super::import::dir_name(&half)).exists());
    drop(lease);
    // Aucun serveur de Colibrì n'a été lancé pour eux (quatre lancements
    // du premier modèle).
    assert_eq!(lines(&trace.join("spawns.log")).len(), 4);
    bench.engine.shutdown().await;
}

/// La règle du contrat sans forçage : seul le mélange d'experts plus gros
/// que la mémoire d'une architecture servie va à Colibrì ; un modèle dense
/// aussi gros reste à llama-server (Colibrì devrait le tenir en mémoire).
#[tokio::test(flavor = "multi_thread")]
async fn only_a_mixture_of_experts_larger_than_the_memory_goes_to_colibri() {
    let mut trace = PathBuf::new();
    let bench = bench_with(|config| trace = fake_settings(config, false));
    // Banc : 24 Gio de VRAM, 64 Gio de RAM → capacité 21,6 + 58 = 79,6 Gio.
    let small = bench.install("simple", 8 * GIB);
    // Mélange d'experts : dit par son architecture (`…moe`).
    let huge = bench.install("huge", 90 * GIB);
    bench.set_arch(&huge, "qwen3moe");
    // Dense (`qwen3`, aucun indice d'experts) et aussi gros.
    let dense = bench.install("dense", 90 * GIB);
    let unserved = bench.install("unserved", 90 * GIB);
    bench.set_arch(&unserved, "llama");
    assert!(!bench.engine.colibri_serves(&small, kept()).await);
    assert!(bench.engine.colibri_serves(&huge, kept()).await);
    assert!(!bench.engine.colibri_serves(&dense, kept()).await);
    assert!(!bench.engine.colibri_serves(&unserved, kept()).await);
    assert!(!bench.engine.colibri_serves("test/absent:Q4", kept()).await);
    let lease = bench.engine.ensure(&small, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    drop(lease);
    let lease = bench.engine.ensure(&dense, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    drop(lease);
    assert!(lines(&trace.join("spawns.log")).is_empty());
    let lease = bench.engine.ensure(&huge, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::Colibri);
    // Chargé : la réponse vient de ce qui tourne.
    assert!(bench.engine.colibri_serves(&huge, kept()).await);
    drop(lease);
    bench.engine.shutdown().await;
}

/// Le réglage « Moteur » du modèle, lu au lancement : « Colibrì » prend un
/// petit modèle et un modèle dense plus gros que la mémoire, « llama.cpp »
/// garde à llama-server le mélange d'experts que « Auto » donnerait à
/// Colibrì ; jamais une architecture que Colibrì ne sert pas.
#[tokio::test(flavor = "multi_thread")]
async fn the_engine_chosen_for_a_model_is_read_at_its_launch() {
    use crate::engine::colibri::route::Preference;
    let mut trace = PathBuf::new();
    let bench = bench_with(|config| trace = fake_settings(config, false));
    let small = bench.install("simple", 8 * GIB);
    let dense = bench.install("dense", 90 * GIB);
    let huge = bench.install("huge", 90 * GIB);
    bench.set_arch(&huge, "qwen3moe");
    let unserved = bench.install("unserved", 8 * GIB);
    bench.set_arch(&unserved, "llama");
    let served_by = async |id: &str| {
        let lease = bench.engine.ensure(id, kept()).await.unwrap();
        let served = lease.served_by;
        drop(lease);
        bench.engine.unload(id).await;
        served
    };
    // Auto (rien de réglé).
    assert_eq!(served_by(&small).await, ServedBy::LlamaCpp);
    assert_eq!(served_by(&dense).await, ServedBy::LlamaCpp);
    assert_eq!(served_by(&huge).await, ServedBy::Colibri);
    // « Colibrì » : quelle que soit la taille, dense compris.
    bench.set_preference(&small, Preference::Colibri);
    bench.set_preference(&dense, Preference::Colibri);
    assert!(bench.engine.colibri_serves(&small, kept()).await);
    assert_eq!(served_by(&small).await, ServedBy::Colibri);
    assert_eq!(served_by(&dense).await, ServedBy::Colibri);
    // « llama.cpp » : même le mélange d'experts plus gros que la mémoire.
    bench.set_preference(&huge, Preference::Llama);
    assert!(!bench.engine.colibri_serves(&huge, kept()).await);
    let spawns = lines(&trace.join("spawns.log")).len();
    assert_eq!(served_by(&huge).await, ServedBy::LlamaCpp);
    assert_eq!(lines(&trace.join("spawns.log")).len(), spawns);
    // Revenu à « Auto » : la règle de nouveau.
    bench.set_preference(&huge, Preference::Auto);
    bench.set_preference(&small, Preference::Auto);
    assert_eq!(served_by(&huge).await, ServedBy::Colibri);
    assert_eq!(served_by(&small).await, ServedBy::LlamaCpp);
    // Architecture non servie : « Colibrì » n'y change rien.
    bench.set_preference(&unserved, Preference::Colibri);
    assert_eq!(served_by(&unserved).await, ServedBy::LlamaCpp);
    bench.engine.shutdown().await;
}

/// Le forçage des essais vaut un réglage « Colibrì », sauf pour un modèle
/// réglé sur « llama.cpp ».
#[tokio::test(flavor = "multi_thread")]
async fn a_model_set_to_llama_cpp_ignores_the_forcing() {
    use crate::engine::colibri::route::Preference;
    let (bench, _trace) = colibri_bench();
    let id = bench.install("simple", GIB);
    assert!(bench.engine.colibri_serves(&id, kept()).await);
    bench.set_preference(&id, Preference::Llama);
    assert!(!bench.engine.colibri_serves(&id, kept()).await);
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    drop(lease);
    bench.engine.shutdown().await;
}

/// Réglage coupé (ou pack en cours de retrait) : le modèle servi par
/// Colibrì est déchargé, les modèles de llama-server restent, et la
/// demande suivante passe par llama-server.
#[tokio::test(flavor = "multi_thread")]
async fn turning_the_pack_off_unloads_its_model_only() {
    let mut pack = None;
    let bench = bench_with(|config| {
        fake_settings(config, true);
        pack = Some(config.colibri.pack.clone());
    });
    let pack = pack.unwrap();
    let id = bench.install("simple", GIB);
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::Colibri);
    let pid = bench.engine.pid_of(&id).unwrap();
    pack.set_enabled(false).unwrap();
    bench.engine.unload_colibri().await;
    assert!(dead(pid).await);
    assert!(bench.engine.running().is_empty());
    // Un déchargement à la demande, pas une panne.
    assert!(lease.unloaded());
    drop(lease);
    assert!(!bench.engine.colibri_serves(&id, kept()).await);
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::LlamaCpp);
    // `unload_colibri` ne touche pas un modèle de llama-server.
    let llama_pid = bench.engine.pid_of(&id).unwrap();
    bench.engine.unload_colibri().await;
    assert!(alive(llama_pid));
    assert_eq!(bench.engine.running().len(), 1);
    drop(lease);
    // Retrait en cours : même effet que le réglage coupé.
    pack.set_enabled(true).unwrap();
    assert!(
        !bench.engine.colibri_serves(&id, kept()).await,
        "running on llama-server"
    );
    bench.engine.unload(&id).await;
    assert!(bench.engine.colibri_serves(&id, kept()).await);
    pack.set_removing(true);
    assert!(!bench.engine.colibri_serves(&id, kept()).await);
    bench.engine.shutdown().await;
}

/// Mort du serveur après le prêt : le modèle sort de la liste, comme pour
/// llama-server, et une nouvelle demande le relance.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_dies_leaves_the_list() {
    let (bench, _trace) = colibri_bench();
    let id = bench.install("simple", GIB);
    drop(bench.engine.ensure(&id, kept()).await.unwrap());
    let pid = bench.engine.pid_of(&id).unwrap();
    // SAFETY : signal à un enfant de cet essai.
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGKILL);
    }
    assert!(until(Duration::from_secs(5), || bench.engine.running().is_empty()).await);
    let lease = bench.engine.ensure(&id, kept()).await.unwrap();
    assert_eq!(lease.served_by, ServedBy::Colibri);
    assert_ne!(bench.engine.pid_of(&id), Some(pid));
    drop(lease);
    bench.engine.shutdown().await;
}

/// Faux serveur dans ce processus, pour les essais du client seul.
async fn in_process(scenario: &str, key: &str) -> (Endpoint, PathBuf, tempfile::TempDir) {
    let dir = crate::engine::tests::temp_dir();
    let trace = dir.path().join("trace");
    std::fs::create_dir_all(&trace).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = FakeServer {
        key: key.to_owned(),
        scenario: scenario.to_owned(),
        trace: trace.clone(),
        down: Default::default(),
    };
    tokio::spawn(server.serve(listener));
    let endpoint = Endpoint::colibri(format!("http://127.0.0.1:{port}"), "our-key").unwrap();
    (endpoint, trace, dir)
}

/// Ce qui prouve que le serveur est le nôtre : ses détails avec notre clé,
/// rien de plus que l'état sans clé.
#[tokio::test(flavor = "multi_thread")]
async fn the_health_probe_tells_our_server_from_another() {
    let (ours, _, _dir) = in_process("simple", "our-key").await;
    assert_eq!(
        inference::health_colibri(&ours).await,
        ColibriHealth::Ready {
            arch: "qwen36".into()
        }
    );
    // Un serveur qui a une AUTRE clé : notre clé ne montre aucun détail.
    let (other, _, _dir2) = in_process("simple", "another-key").await;
    assert_eq!(
        inference::health_colibri(&other).await,
        ColibriHealth::NotOurs
    );
    // Un serveur sans clé : il montre ses détails à tout le monde.
    let (open, _, _dir3) = in_process("simple", "").await;
    assert_eq!(
        inference::health_colibri(&open).await,
        ColibriHealth::NotOurs
    );
    let (down, _, _dir4) = in_process("enginedown", "our-key").await;
    assert_eq!(
        inference::health_colibri(&down).await,
        ColibriHealth::EngineDown
    );
    // Port lié, personne ne répond (chargement) : lecture courte.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let loading = Endpoint::colibri(format!("http://127.0.0.1:{port}"), "our-key").unwrap();
    let started = Instant::now();
    assert_eq!(
        inference::health_colibri(&loading).await,
        ColibriHealth::Loading
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    drop(listener);
    // Plus rien n'écoute.
    assert_eq!(
        inference::health_colibri(&loading).await,
        ColibriHealth::Loading
    );
}

/// Erreurs du dialecte, de bout en bout : flux fermé sans `[DONE]`, contexte
/// dépassé, file pleine.
#[tokio::test(flavor = "multi_thread")]
async fn the_dialect_reads_the_failures_of_colibri() {
    let (endpoint, _, _dir) = in_process("simple", "our-key").await;
    // Raison de fin et usage reçus, mais pas `[DONE]` : un échec.
    assert!(matches!(
        collect(&endpoint, &ask("nodone")).await,
        Err(InferenceError::Interrupted(_))
    ));
    // Coupé après le début du texte.
    assert!(matches!(
        collect(&endpoint, &ask("cut")).await,
        Err(InferenceError::Interrupted(_))
    ));
    assert_eq!(
        collect(&endpoint, &ask("context")).await.unwrap_err(),
        InferenceError::ContextExceeded {
            n_prompt_tokens: None,
            n_ctx: None
        }
    );
    assert_eq!(
        collect(&endpoint, &ask("busy")).await.unwrap_err(),
        InferenceError::Busy
    );
    // Les mêmes erreurs deviennent celles de l'app.
    assert_eq!(
        crate::llm::LlmError::Inference(InferenceError::ContextExceeded {
            n_prompt_tokens: None,
            n_ctx: None
        })
        .chat_kind(),
        Some(crate::chat::ChatErrorKind::ContextFull)
    );
    // Mauvaise clé : refus.
    let stranger = Endpoint::colibri(endpoint.base_url.clone(), "wrong").unwrap();
    assert_eq!(
        collect(&stranger, &ask("bonjour")).await.unwrap_err(),
        InferenceError::Unauthorized
    );
    // Un flux complet passe (contrôle de l'essai).
    assert_eq!(
        collect(&endpoint, &ask("bonjour")).await.unwrap().1,
        "Bonjour !"
    );
}

/// Ce que Colibrì ne sert pas n'est JAMAIS envoyé : ni `/infill`, ni
/// `/tokenize`, ni `/props`, ni schéma JSON, ni image.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_colibri_refuses_ever_reaches_it() {
    let (endpoint, trace, _dir) = in_process("simple", "our-key").await;
    let never = CancellationToken::new;
    assert_eq!(
        inference::infill(&endpoint, &inference::InfillRequest::default(), never())
            .await
            .unwrap_err(),
        InferenceError::ChatOnly("/infill")
    );
    assert_eq!(
        inference::tokenize(&endpoint, "text").await.unwrap_err(),
        InferenceError::ChatOnly("/tokenize")
    );
    assert_eq!(
        inference::props(&endpoint).await.unwrap_err(),
        InferenceError::ChatOnly("/props")
    );
    let mut schema = ask("bonjour");
    schema.response_format = Some(ResponseFormat::JsonObject);
    assert_eq!(
        collect(&endpoint, &schema).await.unwrap_err(),
        InferenceError::ChatOnly("response_format")
    );
    assert_eq!(
        inference::chat_once(&endpoint, &schema, never())
            .await
            .unwrap_err(),
        InferenceError::ChatOnly("response_format")
    );
    let image = ChatRequest::new(vec![Message::user_parts(vec![inference::Part::image(
        "image/png",
        b"x",
    )])]);
    assert_eq!(
        collect(&endpoint, &image).await.unwrap_err(),
        InferenceError::ImageUnsupported
    );
    assert!(
        lines(&trace.join("requests.log")).is_empty(),
        "nothing was sent"
    );
    // Texte et code pour la page.
    let error = crate::llm::LlmError::Inference(InferenceError::ChatOnly("/infill"));
    assert_eq!(
        error.chat_kind(),
        Some(crate::chat::ChatErrorKind::ConversationOnly)
    );
    assert_eq!(error.message(), crate::i18n::t!("llm.conversationOnly"));
}

/// Un appelant qui ne converse pas (Étude, Atelier, correction…) est refusé
/// AVANT tout chargement d'un modèle que Colibrì servirait ; la
/// conversation, elle, l'ouvre.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_conversation_opens_a_model_served_by_colibri() {
    use crate::llm::{LlmError, OpenOptions};
    let mut trace = PathBuf::new();
    let bench = crate::llm::testing::FakeBench::with_config(
        &[("test/big-GGUF:Q4_K_M", "simple")],
        |config| trace = fake_settings(config, true),
    );
    let id = "test/big-GGUF:Q4_K_M";
    let never = CancellationToken::new();
    let loading = std::sync::atomic::AtomicBool::new(false);
    let refused = bench
        .access
        .open(id, OpenOptions::default(), &never, &|| {
            loading.store(true, std::sync::atomic::Ordering::SeqCst)
        })
        .await
        .unwrap_err();
    assert_eq!(refused, LlmError::ConversationOnly);
    assert_eq!(refused.code(), "conversationOnly");
    assert_eq!(
        refused.chat_kind(),
        Some(crate::chat::ChatErrorKind::ConversationOnly)
    );
    // Rien de chargé, rien d'annoncé, rien de lancé.
    assert!(!loading.load(std::sync::atomic::Ordering::SeqCst));
    assert!(bench.engine().running().is_empty());
    assert!(lines(&trace.join("spawns.log")).is_empty());
    assert!(lines(&trace.join("imports.log")).is_empty());
    // La conversation l'ouvre, dans le dialecte de Colibrì.
    let conversation = OpenOptions {
        conversation: true,
        ..OpenOptions::default()
    };
    let session = bench
        .access
        .open(id, conversation, &never, &|| {})
        .await
        .unwrap();
    assert_eq!(session.endpoint.dialect, inference::Dialect::Colibri);
    // Chargé par Colibrì : toujours refusé aux autres, sans le décharger.
    assert_eq!(
        bench
            .access
            .open(id, OpenOptions::default(), &never, &|| {})
            .await
            .unwrap_err(),
        LlmError::ConversationOnly
    );
    assert_eq!(bench.engine().running().len(), 1);
    // « Auto » (correction, Étude) ne retient jamais ce modèle chargé.
    assert_eq!(
        crate::engine::auto::model_for(&bench.access, "", "").await,
        None
    );
    drop(session);
    bench.shutdown().await;
}

/// Essai RÉEL (ignoré : 5 Go de modèle, binaires tiers du pack) : le vrai
/// pack Colibrì 2.5.0 est installé depuis les archives locales
/// `.tools/colibri-proof/dl` dans un dossier de données temporaire sous
/// `.tools/tmp`, un vrai Qwen3-8B (architecture `qwen3`, famille qwen36)
/// est importé et servi sur le PROCESSEUR (`--gpu none` : la carte n'est
/// pas disputée) par le moteur de l'app, une courte conversation passe par
/// le client d'inférence, puis tout est arrêté. Vérifie : texte non vide,
/// raison de fin, usage, plus aucun processus du pack, rien d'écrit hors du
/// dossier de données (dont `$HOME/colibri-logs`), journal présent.
///
/// À lancer seul :
/// `CARGO_BUILD_JOBS=4 cargo test --manifest-path src-tauri/Cargo.toml --locked -p chatonlm --lib -- --ignored --nocapture a_real_small_model_is_served_on_the_processor`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "vrai pack Colibrì et vrai modèle de 5 Go, à lancer à la main"]
async fn a_real_small_model_is_served_on_the_processor() {
    use super::Platform;
    use crate::engine::{Engine, Models};
    use crate::local_models::{LocalModel, ModelCapabilities, ModelSource};
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let project = std::fs::canonicalize(project).unwrap();
    let archives = project.join(".tools/colibri-proof/dl");
    let gguf = project.join(
        ".tools/real-data/image-models/blobs/120307ba529eb2439d6c430d94104dabd578497bc7bfe7e322b5d9933b449bd4/Qwen3-8B-Q4_K_M.gguf",
    );
    // Autre modèle par variables (preuve sur un très gros modèle, sur la
    // carte) : `CHATONLM_PROOF_GGUF` (premier morceau), `CHATONLM_PROOF_ARCH`,
    // `CHATONLM_PROOF_GPU=1`.
    let big = std::env::var_os("CHATONLM_PROOF_GGUF").map(PathBuf::from);
    let on_card = std::env::var_os("CHATONLM_PROOF_GPU").is_some();
    let arch = std::env::var("CHATONLM_PROOF_ARCH").unwrap_or_else(|_| "qwen3".into());
    let gguf = big.unwrap_or(gguf);
    assert!(archives.is_dir() && gguf.is_file(), "local files missing");
    let home_logs = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("colibri-logs"));
    let logs_before = home_logs.as_ref().map(|dir| dir.exists());

    let dir = crate::engine::tests::temp_dir();
    let data = dir.path().join("data");
    // 1. Pack installé depuis les vraies archives (comme l'essai réel du
    //    lot B).
    let started = Instant::now();
    let root = data.join("engine").join("colibri");
    let pins = super::pins::current()
        .cloned()
        .expect("pins of this system");
    let downloads = root.join(super::DOWNLOADS);
    std::fs::create_dir_all(&downloads).unwrap();
    for archive in [&pins.terminal, &pins.engine] {
        std::fs::copy(archives.join(&archive.file), downloads.join(&archive.file)).unwrap();
    }
    super::manager::install_from(
        &root,
        Platform::Linux,
        &pins,
        &super::missing_library,
        &AtomicBool::new(false),
    )
    .unwrap_or_else(|failure| panic!("install: {:?} {}", failure.code, failure.detail));
    println!("pack installed in {:.1} s", started.elapsed().as_secs_f32());

    // 2. Moteur de l'app : vrai pack, processeur imposé, modèle forcé vers
    //    Colibrì (il tient dans la mémoire).
    struct OneModel(LocalModel);
    impl Models for OneModel {
        fn local<'a>(
            &'a self,
            id: &'a str,
        ) -> futures_util::future::BoxFuture<'a, crate::error::AppResult<Option<LocalModel>>>
        {
            let found = (self.0.id == id).then(|| self.0.clone());
            Box::pin(async move { Ok(found) })
        }
        fn machine(
            &self,
        ) -> futures_util::future::BoxFuture<'_, Option<crate::hub::hardware::Machine>> {
            Box::pin(async { None })
        }
        fn machine_now(
            &self,
        ) -> futures_util::future::BoxFuture<'_, Option<crate::hub::hardware::Machine>> {
            Box::pin(async { None })
        }
    }
    let id = "unsloth/Qwen3-8B-GGUF:Q4_K_M".to_owned();
    let model = LocalModel {
        id: id.clone(),
        display_name: "Qwen3-8B".into(),
        repo: "unsloth/Qwen3-8B-GGUF".into(),
        quant: "Q4_K_M".into(),
        path: gguf.to_string_lossy().into_owned(),
        mmproj: None,
        size_bytes: std::fs::metadata(&gguf).unwrap().len(),
        context_max: Some(40_960),
        capabilities: ModelCapabilities::default(),
        arch: Some(arch),
        params_label: Some("8.2B".into()),
        installed_at: 0,
        source: ModelSource::Hf,
    };
    // Un binaire quelconque : llama-server n'est jamais lancé ici.
    let mut config = Config::new(Some(std::env::current_exe().unwrap()), &data);
    config.colibri.force = true;
    config.force_cpu = !on_card;
    assert!(config.colibri.runtime().is_some(), "the pack is usable");
    let engine = Engine::new(config, Arc::new(OneModel(model)));
    let options = LoadOptions {
        ctx: Some(if on_card { 8192 } else { 4096 }),
        ..LoadOptions::default()
    };
    assert!(engine.colibri_serves(&id, options).await);

    // 3. Import, lancement, prêt.
    let started = Instant::now();
    let lease = engine.ensure(&id, options).await.unwrap_or_else(|error| {
        panic!(
            "ensure: {error} ; failures: {:?}",
            engine.colibri_failures()
        )
    });
    println!(
        "imported and ready in {:.1} s",
        started.elapsed().as_secs_f32()
    );
    assert_eq!(
        lease.served_by,
        ServedBy::Colibri,
        "{:?}",
        engine.colibri_failures()
    );
    assert!(engine.colibri_failures().is_empty());
    let shown = &engine.running()[0];
    assert!(shown.cpu_only != on_card && !shown.cpu_fallback);
    println!(
        "shown: {} bytes, {} on the card",
        shown.size_bytes, shown.vram_bytes
    );
    let pid = engine.pid_of(&id).unwrap();

    // 4. Une courte conversation en flux, sans réflexion.
    let mut request = ChatRequest::new(vec![
        Message::system("Tu réponds en une phrase courte."),
        Message::user("Dis bonjour en une phrase."),
    ]);
    request.think = Think::Off;
    request.max_tokens = Some(if on_card { 150 } else { 40 });
    if on_card {
        // Une vraie question, pour mesurer un débit.
        request.messages = vec![Message::user(
            "Explique en détail comment fonctionne un moteur à quatre temps.",
        )];
    }
    let started = Instant::now();
    let (reasoning, content, done) = collect(&lease.endpoint, &request).await.unwrap();
    println!(
        "reply in {:.1} s: {content:?} (reasoning: {} chars) ; {done:?}",
        started.elapsed().as_secs_f32(),
        reasoning.len()
    );
    assert!(!content.trim().is_empty());
    assert!(reasoning.is_empty(), "thinking was turned off");
    let Event::Done {
        finish_reason,
        usage,
        timings,
    } = done
    else {
        unreachable!()
    };
    assert!(matches!(
        finish_reason,
        FinishReason::Stop | FinishReason::Length
    ));
    let usage = usage.expect("usage in the last chunk");
    assert!(usage.prompt > 0 && usage.completion > 0, "{usage:?}");
    println!(
        "{} tokens, {:.1} tokens/s (first token included)",
        usage.completion,
        f64::from(usage.completion) / started.elapsed().as_secs_f64()
    );
    assert!(timings.is_none());
    // Ce que le client refuse d'envoyer.
    assert_eq!(
        inference::tokenize(&lease.endpoint, "x").await.unwrap_err(),
        InferenceError::ChatOnly("/tokenize")
    );

    // 5. Arrêt.
    drop(lease);
    let started = Instant::now();
    engine.shutdown().await;
    println!("stopped in {:.1} s", started.elapsed().as_secs_f32());
    assert!(dead(pid).await, "the Python of the pack");
    // Plus aucun processus lancé depuis ce dossier de données (Python,
    // moteur `qwen36`).
    let prefix = data.to_string_lossy().into_owned();
    let left: Vec<String> = std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.parse::<u32>().ok()?;
            let line = std::fs::read(entry.path().join("cmdline")).ok()?;
            let line = String::from_utf8_lossy(&line).replace('\0', " ");
            line.contains(&prefix).then_some(format!("{name}: {line}"))
        })
        .collect();
    assert!(left.is_empty(), "processes left: {left:?}");

    // 6. Écritures : journal présent, rien dans `$HOME/colibri-logs`.
    let log = data.join("logs").join(run::log_name(&id));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("listening on"), "{text}");
    println!("log: {} ({} bytes)", log.display(), text.len());
    let tail: Vec<&str> = text.lines().rev().take(8).collect();
    for line in tail.iter().rev() {
        println!("  | {}", line.chars().take(160).collect::<String>());
    }
    assert_eq!(
        home_logs.as_ref().map(|dir| dir.exists()),
        logs_before,
        "$HOME/colibri-logs must not appear"
    );
    let mut written: Vec<String> = Vec::new();
    for sub in ["engine/colibri/run", "engine/colibri/models", "logs"] {
        let mut stack = vec![data.join(sub)];
        while let Some(folder) = stack.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    written.push(
                        path.strip_prefix(&data)
                            .unwrap()
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
        }
    }
    written.sort();
    println!("written under the data folder:\n  {}", written.join("\n  "));
}
