//! Corps d'une requête selon la langue du serveur ([`Dialect`]) : tout pour
//! `llama-server` ; pour un fournisseur distant (modèles distants, clé de
//! l'utilisateur), seuls les champs de l'API d'OpenAI, et ceux de Mistral
//! pour Mistral, qui refuse tout champ inconnu (422 « extra_forbidden »).
//!
//! Retirés pour un distant : `chat_template_kwargs`, `reasoning_effort` (un
//! modèle sans réflexion le refuse chez OpenAI), `top_k`, `min_p`,
//! `repeat_penalty`, `repeat_last_n`, `cache_prompt` (propres à llama.cpp),
//! et dans les messages `reasoning_content` et `name`. Mistral : pas de
//! `stream_options` (l'usage vient toujours en fin de flux), `seed` devient
//! `random_seed`, et les identifiants des appels d'outils prennent sa forme
//! (neuf lettres ou chiffres) : un appel fait par un modèle local plus tôt
//! dans la conversation serait refusé sinon.
//!
//! Colibrì (pack facultatif, version épinglée 2.5.0 ; contrat 119 § 3,
//! relevé dans son `openai_server.py`) : seuls les champs qu'il honore
//! ([`COLIBRI_FIELDS`]). Il REFUSE par 400 les pénalités non nulles,
//! `logit_bias`, `logprobs`, `response_format` (hors une famille), et ignore
//! `seed`, `top_k`, `min_p`, `repeat_penalty` : rien de cela n'est envoyé.
//! - Réflexion : sans consigne, le serveur réfléchit au niveau le plus haut
//!   de la famille. `enable_thinking` est donc TOUJOURS envoyé
//!   ([`colibri_thinking`]) : coupée → `false` ; demandée → `true` avec
//!   `reasoning_effort: "high"` (et non le « xhigh » par défaut de
//!   plusieurs familles) ; effort réglé → `low` ou `high` (« medium » est
//!   refusé par la famille qwen4 : il devient `low`) ; sans choix
//!   ([`super::Think::Default`] : l'app ne sait pas que le modèle réfléchit et
//!   ne montre pas le réglage) → `false`. `thinking_budget_tokens` n'existe
//!   pas chez lui.
//! - Message système : la famille qwen38 refuse un message système qui
//!   n'est pas le premier. Tous les messages système sont donc fusionnés en
//!   UN, placé en tête (textes joints par une ligne vide, dans l'ordre),
//!   pour toutes les familles.
//! - `stop` : quatre chaînes au plus (les premières).
//! - Messages : `name` retiré, `reasoning_content` gardé (le serveur s'en
//!   sert pour retrouver son cache).
//! - Jamais envoyés (refus avant l'envoi, `refusal`) : un schéma JSON et une
//!   image (pas de tour de vision dans ce lot).

use serde_json::{Map, Value, json};

use super::types::{ChatRequest, Content, Part};
use super::{Dialect, InferenceError};

/// Champs du corps honorés par Colibrì 2.5.0 (plus `enable_thinking` et
/// `reasoning_effort`, posés par [`colibri_thinking`]).
const COLIBRI_FIELDS: &[&str] = &[
    "model",
    "messages",
    "stream",
    "stream_options",
    "tools",
    "max_tokens",
    "temperature",
    "top_p",
    "stop",
];

/// Champs d'un message pour Colibrì.
const COLIBRI_MESSAGE_FIELDS: &[&str] = &[
    "role",
    "content",
    "reasoning_content",
    "tool_calls",
    "tool_call_id",
];

/// Chaînes d'arrêt au plus (au-delà : 400).
const COLIBRI_MAX_STOP: usize = 4;

/// Requête que ce serveur refuserait (ou point d'accès qu'il n'a pas) :
/// jamais envoyée. Colibrì : schéma JSON, image jointe.
pub(super) fn refusal(dialect: Dialect, request: &ChatRequest) -> Option<InferenceError> {
    if dialect != Dialect::Colibri {
        return None;
    }
    if request.response_format.is_some() {
        return Some(InferenceError::ChatOnly("response_format"));
    }
    let image = request
        .messages
        .iter()
        .any(|message| match &message.content {
            Content::Parts(parts) => parts.iter().any(|part| matches!(part, Part::ImageUrl(_))),
            Content::Text(_) => false,
        });
    image.then_some(InferenceError::ImageUnsupported)
}

/// Champs du corps compris par l'API d'OpenAI (OpenRouter, Ollama, serveurs
/// compatibles).
const OPENAI_FIELDS: &[&str] = &[
    "model",
    "messages",
    "stream",
    "stream_options",
    "tools",
    "response_format",
    "max_tokens",
    "temperature",
    "top_p",
    "presence_penalty",
    "frequency_penalty",
    "seed",
    "stop",
];

/// Champs du corps compris par Mistral.
const MISTRAL_FIELDS: &[&str] = &[
    "model",
    "messages",
    "stream",
    "tools",
    "response_format",
    "max_tokens",
    "temperature",
    "top_p",
    "presence_penalty",
    "frequency_penalty",
    "random_seed",
    "stop",
];

/// Champs d'un message, pour tout fournisseur distant.
const MESSAGE_FIELDS: &[&str] = &["role", "content", "tool_calls", "tool_call_id"];

/// Adapte `body` (corps complet de `/v1/chat/completions`) à `dialect`.
pub(super) fn adapt(dialect: Dialect, body: &mut Value) {
    let fields = match dialect {
        Dialect::LlamaServer => return,
        Dialect::Colibri => return colibri(body),
        Dialect::OpenAi => OPENAI_FIELDS,
        Dialect::Mistral => MISTRAL_FIELDS,
    };
    let Some(object) = body.as_object_mut() else {
        return;
    };
    if dialect == Dialect::Mistral
        && let Some(seed) = object.shift_remove("seed")
    {
        object.insert("random_seed".into(), seed);
    }
    object.retain(|key, _| fields.contains(&key.as_str()));
    let Some(messages) = object.get_mut("messages").and_then(Value::as_array_mut) else {
        return;
    };
    for message in messages.iter_mut().filter_map(Value::as_object_mut) {
        message.retain(|key, _| MESSAGE_FIELDS.contains(&key.as_str()));
        if dialect == Dialect::Mistral {
            mistral_ids(message);
        }
    }
}

/// Corps pour Colibrì (voir l'en-tête du fichier).
fn colibri(body: &mut Value) {
    let Some(object) = body.as_object_mut() else {
        return;
    };
    let (thinking, effort) = colibri_thinking(object);
    object.retain(|key, _| COLIBRI_FIELDS.contains(&key.as_str()));
    object.insert("enable_thinking".into(), json!(thinking));
    if let Some(effort) = effort {
        object.insert("reasoning_effort".into(), json!(effort));
    }
    if let Some(stop) = object.get_mut("stop").and_then(Value::as_array_mut) {
        stop.truncate(COLIBRI_MAX_STOP);
    }
    let Some(messages) = object.get_mut("messages").and_then(Value::as_array_mut) else {
        return;
    };
    for message in messages.iter_mut().filter_map(Value::as_object_mut) {
        message.retain(|key, _| COLIBRI_MESSAGE_FIELDS.contains(&key.as_str()));
    }
    system_first(messages);
}

/// Réflexion demandée à Colibrì, lue dans le corps de llama-server
/// (`chat_template_kwargs.enable_thinking`, `reasoning_effort`) :
/// (`enable_thinking`, `reasoning_effort`).
fn colibri_thinking(body: &Map<String, Value>) -> (bool, Option<&'static str>) {
    match body.get("reasoning_effort").and_then(Value::as_str) {
        Some("high") => return (true, Some("high")),
        Some(_) => return (true, Some("low")),
        None => {}
    }
    match body
        .get("chat_template_kwargs")
        .and_then(|kwargs| kwargs.get("enable_thinking"))
        .and_then(Value::as_bool)
    {
        Some(true) => (true, Some("high")),
        Some(false) | None => (false, None),
    }
}

/// Fusionne tous les messages système en un seul, en tête (textes joints
/// par une ligne vide, dans l'ordre) ; sans message système : rien.
fn system_first(messages: &mut Vec<Value>) {
    let is_system = |message: &Value| message["role"] == "system";
    let systems = messages.iter().filter(|message| is_system(message)).count();
    if systems == 0 || (systems == 1 && messages.first().is_some_and(is_system)) {
        return;
    }
    let text = |content: &Value| match content {
        Value::String(text) => text.clone(),
        // Parties : leurs textes (un message système n'a pas d'image).
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    };
    let merged = messages
        .iter()
        .filter(|message| is_system(message))
        .map(|message| text(&message["content"]))
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    messages.retain(|message| !is_system(message));
    messages.insert(0, json!({ "role": "system", "content": merged }));
}

/// Identifiants des appels d'outils sous la forme de Mistral.
fn mistral_ids(message: &mut Map<String, Value>) {
    if let Some(Value::String(id)) = message.get_mut("tool_call_id") {
        *id = mistral_id(id);
    }
    for call in message
        .get_mut("tool_calls")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if let Some(Value::String(id)) = call.get_mut("id") {
            *id = mistral_id(id);
        }
    }
}

/// Identifiant d'appel accepté par Mistral (`[a-zA-Z0-9]{9}`) : celui donné
/// s'il l'est déjà (appel fait par Mistral), sinon une empreinte stable du
/// texte (même appel et même réponse : même identifiant).
pub(super) fn mistral_id(id: &str) -> String {
    if id.len() == 9 && id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return id.to_owned();
    }
    // FNV-1a 64 bits, écrit en base 62 sur neuf caractères.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    (0..9)
        .map(|_| {
            let digit = DIGITS[(hash % 62) as usize] as char;
            hash /= 62;
            digit
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::inference::{ChatRequest, Effort, Message, Part, ResponseFormat, Think, ToolCall};

    /// Colibrì : exactement les champs qu'il honore, `enable_thinking`
    /// toujours là, rien de ce qu'il refuse (pénalités, `response_format`)
    /// ni de ce qu'il ignore (`seed`, `top_k`…).
    #[test]
    fn colibri_gets_only_what_it_honours() {
        let mut request = everything();
        request.stop = (0..6).map(|n| format!("s{n}")).collect();
        let body = request.body_for(Dialect::Colibri, true);
        assert_eq!(
            keys(&body),
            [
                "model",
                "messages",
                "stream",
                "stream_options",
                "tools",
                "max_tokens",
                "temperature",
                "top_p",
                "stop",
                "enable_thinking",
                "reasoning_effort",
            ]
        );
        assert_eq!(body["stream_options"], json!({ "include_usage": true }));
        assert_eq!(body["stop"], json!(["s0", "s1", "s2", "s3"]));
        for message in body["messages"].as_array().unwrap() {
            for key in keys(message) {
                assert!(COLIBRI_MESSAGE_FIELDS.contains(&key), "{key}");
            }
        }
        // La réflexion d'un tour précédent est gardée, le nom de l'outil non.
        assert_eq!(body["messages"][1]["reasoning_content"], "thinking");
        assert!(body["messages"][2].get("name").is_none());
        assert_eq!(body["messages"][2]["tool_call_id"], "call_0");
        // Sans flux : pas d'options de flux.
        assert!(
            request
                .body_for(Dialect::Colibri, false)
                .get("stream_options")
                .is_none()
        );
    }

    /// `enable_thinking` part à CHAQUE requête (sans lui, le serveur
    /// réfléchit au plus haut niveau), d'après le réglage de la requête.
    #[test]
    fn colibri_is_always_told_whether_to_think() {
        let thinking = |think: Think| {
            let mut request = ChatRequest::new(vec![Message::user("hi")]);
            request.think = think;
            // Un budget n'existe pas chez Colibrì.
            request.thinking_budget = Some(64);
            let body = request.body_for(Dialect::Colibri, true);
            assert!(body.get("chat_template_kwargs").is_none());
            assert!(body.get("thinking_budget_tokens").is_none());
            (
                body["enable_thinking"].as_bool(),
                body.get("reasoning_effort")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            )
        };
        assert_eq!(thinking(Think::Off), (Some(false), None));
        assert_eq!(thinking(Think::Default), (Some(false), None));
        assert_eq!(thinking(Think::On), (Some(true), Some("high".into())));
        assert_eq!(
            thinking(Think::Effort(Effort::High)),
            (Some(true), Some("high".into()))
        );
        assert_eq!(
            thinking(Think::Effort(Effort::Low)),
            (Some(true), Some("low".into()))
        );
        // « medium » est refusé par une famille : jamais envoyé.
        assert_eq!(
            thinking(Think::Effort(Effort::Medium)),
            (Some(true), Some("low".into()))
        );
    }

    /// Les messages système sont fusionnés en un seul, en tête.
    #[test]
    fn colibri_gets_one_system_message_first() {
        let roles = |body: &Value| -> Vec<String> {
            body["messages"]
                .as_array()
                .unwrap()
                .iter()
                .map(|message| message["role"].as_str().unwrap().to_owned())
                .collect()
        };
        let request = ChatRequest::new(vec![
            Message::user("hi"),
            Message::system("be brief"),
            Message::assistant("hello"),
            Message::system("answer in French"),
            Message::user("again"),
        ]);
        let body = request.body_for(Dialect::Colibri, true);
        assert_eq!(roles(&body), ["system", "user", "assistant", "user"]);
        assert_eq!(
            body["messages"][0]["content"],
            "be brief\n\nanswer in French"
        );
        assert_eq!(body["messages"][1]["content"], "hi");
        assert_eq!(body["messages"][3]["content"], "again");
        // Déjà seul et premier : rien ne bouge ; aucun : rien d'ajouté.
        let request = ChatRequest::new(vec![Message::system("s"), Message::user("u")]);
        let body = request.body_for(Dialect::Colibri, true);
        assert_eq!(roles(&body), ["system", "user"]);
        assert_eq!(body["messages"][0]["content"], "s");
        let request = ChatRequest::new(vec![Message::user("u")]);
        assert_eq!(roles(&request.body_for(Dialect::Colibri, true)), ["user"]);
        // Pour llama-server, l'ordre de l'appelant est gardé.
        let request = ChatRequest::new(vec![Message::user("u"), Message::system("s")]);
        assert_eq!(
            roles(&request.body_for(Dialect::LlamaServer, true)),
            ["user", "system"]
        );
    }

    /// Ce que Colibrì refuserait n'est jamais envoyé : schéma JSON, image.
    #[test]
    fn colibri_is_never_sent_what_it_refuses() {
        let plain = ChatRequest::new(vec![Message::user("hi")]);
        assert_eq!(refusal(Dialect::Colibri, &plain), None);
        let mut schema = plain.clone();
        schema.response_format = Some(ResponseFormat::JsonObject);
        assert_eq!(
            refusal(Dialect::Colibri, &schema),
            Some(InferenceError::ChatOnly("response_format"))
        );
        let image = ChatRequest::new(vec![Message::user_parts(vec![
            Part::Text("look".into()),
            Part::image("image/png", b"x"),
        ])]);
        assert_eq!(
            refusal(Dialect::Colibri, &image),
            Some(InferenceError::ImageUnsupported)
        );
        // Les autres serveurs reçoivent tout.
        for dialect in [Dialect::LlamaServer, Dialect::OpenAi, Dialect::Mistral] {
            assert_eq!(refusal(dialect, &schema), None);
            assert_eq!(refusal(dialect, &image), None);
        }
    }

    /// Requête où chaque réglage est posé, appel d'outil et réflexion compris.
    fn everything() -> ChatRequest {
        let mut assistant = Message::assistant("");
        assistant.reasoning_content = Some("thinking".into());
        assistant.tool_calls = vec![ToolCall {
            id: "call_0".into(),
            name: "web_search".into(),
            arguments: "{}".into(),
        }];
        ChatRequest {
            model: Some("mistral-small-latest".into()),
            messages: vec![
                Message::user("hi"),
                assistant,
                Message::tool("call_0", "web_search", "{}"),
            ],
            tools: vec![json!({ "type": "function", "function": { "name": "web_search" } })],
            think: Think::Effort(Effort::High),
            thinking_budget: Some(64),
            response_format: Some(ResponseFormat::JsonObject),
            max_tokens: Some(8),
            temperature: Some(0.5),
            top_p: Some(0.5),
            top_k: Some(20),
            min_p: Some(0.125),
            repeat_penalty: Some(1.5),
            presence_penalty: Some(0.25),
            frequency_penalty: Some(0.25),
            repeat_last_n: Some(64),
            seed: Some(7),
            stop: vec!["\n".into()],
            cache_prompt: Some(true),
        }
    }

    fn keys(value: &Value) -> Vec<&str> {
        value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect()
    }

    #[test]
    fn llama_server_gets_everything() {
        let request = everything();
        assert_eq!(
            request.body_for(Dialect::LlamaServer, true),
            request.body(true)
        );
        let body = request.body(true);
        for key in [
            "top_k",
            "cache_prompt",
            "reasoning_effort",
            "repeat_last_n",
            "thinking_budget_tokens",
        ] {
            assert!(body.get(key).is_some(), "{key}");
        }
    }

    #[test]
    fn a_remote_provider_gets_no_llama_field() {
        let request = everything();
        let body = request.body_for(Dialect::OpenAi, true);
        assert_eq!(
            keys(&body),
            [
                "model",
                "messages",
                "stream",
                "stream_options",
                "tools",
                "response_format",
                "max_tokens",
                "temperature",
                "top_p",
                "presence_penalty",
                "frequency_penalty",
                "seed",
                "stop",
            ]
        );
        for message in body["messages"].as_array().unwrap() {
            for key in keys(message) {
                assert!(MESSAGE_FIELDS.contains(&key), "{key}");
            }
        }
        // Les identifiants restent tels quels hors de Mistral.
        assert_eq!(body["messages"][1]["tool_calls"][0]["id"], "call_0");
        assert_eq!(body["messages"][2]["tool_call_id"], "call_0");
        // Réflexion coupée ou demandée : rien d'envoyé.
        let mut off = everything();
        off.think = Think::Off;
        assert!(
            off.body_for(Dialect::OpenAi, false)
                .get("chat_template_kwargs")
                .is_none()
        );
    }

    #[test]
    fn mistral_gets_its_own_names_and_ids() {
        let body = everything().body_for(Dialect::Mistral, true);
        assert_eq!(
            keys(&body),
            [
                "model",
                "messages",
                "stream",
                "tools",
                "response_format",
                "max_tokens",
                "temperature",
                "top_p",
                "presence_penalty",
                "frequency_penalty",
                "stop",
                "random_seed",
            ]
        );
        assert_eq!(body["random_seed"], 7);
        let call = body["messages"][1]["tool_calls"][0]["id"].as_str().unwrap();
        assert_eq!(call.len(), 9);
        assert!(call.bytes().all(|b| b.is_ascii_alphanumeric()));
        // L'appel et sa réponse gardent le même identifiant.
        assert_eq!(body["messages"][2]["tool_call_id"], call);
        assert_eq!(mistral_id("aB3dE6gH9"), "aB3dE6gH9");
        assert_ne!(mistral_id("call_0"), mistral_id("call_1"));
    }
}
