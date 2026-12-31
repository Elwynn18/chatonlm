//! Quel moteur sert un modèle : Colibrì ou `llama-server` (contrat 119
//! § 3). Règle pure ([`decide`]), sans état ni fichier : le moteur lui donne
//! les faits ([`Facts`]) au moment de lancer le modèle.
//!
//! Colibrì sert un modèle si TOUT ceci tient, sinon llama.cpp :
//! 1. le pack est utilisable (installé, vérifié, activé, pas en cours de
//!    retrait : [`super::Pack::runtime`]) ;
//! 2. l'architecture GGUF du modèle est servie par la version épinglée
//!    ([`super::families::family`]) ;
//! 3. Colibrì n'a pas déjà échoué pour ce modèle pendant cette session ;
//! 4. le modèle ne tient pas dans la mémoire où il irait (90 % de la VRAM
//!    plus la RAM moins 6 Gio, `hub::fit::capacity` ; la RAM seule si le
//!    processeur est demandé), d'après l'estimation du moteur
//!    (`engine::estimate` : poids sans le tenseur lu à la demande, cache de
//!    contexte, marge). Machine inconnue : llama.cpp ;
//! 5. c'est un mélange d'experts (`<arch>.expert_count` de l'en-tête local,
//!    sinon l'indice du nom, `hub::fit::experts_hint`) : chez Colibrì, un
//!    modèle dense doit tenir en mémoire, seuls les experts sont lus sur le
//!    disque. Un modèle dense hors mémoire reste à llama.cpp.
//!
//! Le réglage par modèle « Moteur : Auto / llama.cpp / Colibrì »
//! ([`Preference`], onglet Models des réglages, `model_prefs.engine`) passe
//! outre les conditions 4 et 5 : « Colibrì » le prend quelle que soit sa
//! taille, « llama.cpp » ne le lui donne jamais. Les essais forcent Colibrì
//! pour un petit modèle par `CHATONLM_COLIBRI_FORCE=1` ([`forced`], builds de
//! débogage ou `e2e` seulement), qui vaut un réglage « Colibrì » tant que le
//! modèle n'a pas le sien.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::families::{self, Family};

/// Variable des essais de l'app : tout modèle d'une architecture servie va
/// à Colibrì, même s'il tient dans la mémoire.
pub const FORCE_ENV: &str = "CHATONLM_COLIBRI_FORCE";

/// Colibrì forcé par `CHATONLM_COLIBRI_FORCE=1` (builds de débogage ou `e2e`
/// seulement, comme `CHATONLM_LLAMA_CPU_ONLY` : jamais dans une version
/// publiée).
pub fn forced() -> bool {
    #[cfg(any(debug_assertions, feature = "e2e"))]
    {
        crate::engine::options::cpu_only_value(std::env::var_os(FORCE_ENV).as_deref())
    }
    #[cfg(not(any(debug_assertions, feature = "e2e")))]
    {
        false
    }
}

/// Réglage par modèle « Moteur » (onglet Models des réglages), gardé dans
/// `model_prefs.engine`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "ModelEnginePreference")]
pub enum Preference {
    /// La règle du contrat.
    #[default]
    Auto,
    /// Toujours llama.cpp.
    Llama,
    /// Colibrì dès qu'il sait servir le modèle, même s'il tient en mémoire.
    Colibri,
}

impl Preference {
    /// Valeur de la colonne `model_prefs.engine`.
    pub fn stored(self) -> &'static str {
        match self {
            Preference::Auto => "auto",
            Preference::Llama => "llama",
            Preference::Colibri => "colibri",
        }
    }

    /// Préférence d'une valeur de la colonne ; `None` : valeur inconnue.
    pub fn from_stored(value: &str) -> Option<Preference> {
        [Preference::Auto, Preference::Llama, Preference::Colibri]
            .into_iter()
            .find(|preference| preference.stored() == value)
    }
}

/// Ce que la décision regarde.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts<'a> {
    /// Pack utilisable (`Pack::runtime` rend un lot).
    pub pack: bool,
    /// `general.architecture` du GGUF, si la base la connaît.
    pub arch: Option<&'a str>,
    /// Mémoire estimée du modèle au contexte demandé.
    pub need: u64,
    /// Mémoire utilisable de la machine ; `None` : machine inconnue.
    pub capacity: Option<u64>,
    /// Mélange d'experts (en-tête GGUF local, sinon indice du nom).
    pub experts: bool,
    pub preference: Preference,
    /// Colibrì a échoué pour ce modèle pendant cette session.
    pub failed: bool,
}

/// Pourquoi llama.cpp sert le modèle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Pack absent, coupé, ou en cours de retrait.
    NoPack,
    /// Architecture inconnue de la base, ou pas servie par Colibrì.
    Unserved,
    /// Colibrì a échoué pour ce modèle pendant cette session (repli).
    Failed,
    /// Réglage du modèle : llama.cpp.
    Preferred,
    /// Mémoire de la machine inconnue : rien ne dit qu'il n'y tient pas.
    UnknownMachine,
    /// Le modèle tient dans la mémoire.
    Fits,
    /// Plus gros que la mémoire mais dense : Colibrì ne lit sur le disque
    /// que les experts d'un mélange d'experts.
    Dense,
}

/// Moteur retenu, avec sa raison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Colibri(Family),
    Llama(Why),
}

impl Verdict {
    pub fn colibri(self) -> Option<Family> {
        match self {
            Verdict::Colibri(family) => Some(family),
            Verdict::Llama(_) => None,
        }
    }
}

/// Moteur d'un modèle d'après `facts` (voir l'en-tête du fichier).
pub fn decide(facts: Facts<'_>) -> Verdict {
    if !facts.pack {
        return Verdict::Llama(Why::NoPack);
    }
    let Some(family) = facts.arch.and_then(families::family) else {
        return Verdict::Llama(Why::Unserved);
    };
    if facts.failed {
        return Verdict::Llama(Why::Failed);
    }
    match facts.preference {
        Preference::Llama => Verdict::Llama(Why::Preferred),
        Preference::Colibri => Verdict::Colibri(family),
        Preference::Auto => match facts.capacity {
            None => Verdict::Llama(Why::UnknownMachine),
            Some(capacity) if facts.need <= capacity => Verdict::Llama(Why::Fits),
            Some(_) if facts.experts => Verdict::Colibri(family),
            Some(_) => Verdict::Llama(Why::Dense),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    /// Mélange d'experts de 76 Gio d'une architecture servie, machine de
    /// 24 Gio de VRAM et 64 Gio de RAM (capacité : 21,6 + 58 = 79,6 Gio),
    /// pack prêt.
    fn big() -> Facts<'static> {
        Facts {
            pack: true,
            arch: Some("qwen4exp"),
            need: 90 * GIB,
            capacity: Some(79 * GIB),
            experts: true,
            preference: Preference::Auto,
            failed: false,
        }
    }

    #[test]
    fn a_served_model_larger_than_the_memory_goes_to_colibri() {
        assert_eq!(decide(big()), Verdict::Colibri(Family::Qwen38));
        assert_eq!(decide(big()).colibri(), Some(Family::Qwen38));
    }

    /// Chaque condition du contrat, retirée une à une, rend llama.cpp avec
    /// sa raison.
    #[test]
    fn each_missing_condition_keeps_llama() {
        assert_eq!(
            decide(Facts {
                pack: false,
                ..big()
            }),
            Verdict::Llama(Why::NoPack)
        );
        for arch in [None, Some("llama"), Some("gemma3")] {
            assert_eq!(
                decide(Facts { arch, ..big() }),
                Verdict::Llama(Why::Unserved),
                "{arch:?}"
            );
        }
        // Il tient dans la mémoire (à l'octet près : « ne tient pas » = plus
        // grand, strictement).
        assert_eq!(
            decide(Facts {
                need: 79 * GIB,
                ..big()
            }),
            Verdict::Llama(Why::Fits)
        );
        assert_eq!(
            decide(Facts {
                need: 79 * GIB + 1,
                ..big()
            }),
            Verdict::Colibri(Family::Qwen38)
        );
        assert_eq!(
            decide(Facts {
                capacity: None,
                ..big()
            }),
            Verdict::Llama(Why::UnknownMachine)
        );
        // Dense et hors mémoire : llama.cpp (Colibrì devrait le tenir en
        // mémoire) ; dense qui tient : « il tient », la mémoire d'abord.
        assert_eq!(
            decide(Facts {
                experts: false,
                ..big()
            }),
            Verdict::Llama(Why::Dense)
        );
        assert_eq!(
            decide(Facts {
                experts: false,
                need: 79 * GIB,
                ..big()
            }),
            Verdict::Llama(Why::Fits)
        );
        assert_eq!(
            decide(Facts {
                failed: true,
                ..big()
            }),
            Verdict::Llama(Why::Failed)
        );
        assert!(decide(big()).colibri().is_some());
        assert_eq!(
            decide(Facts {
                pack: false,
                ..big()
            })
            .colibri(),
            None
        );
    }

    /// Le réglage du modèle (ou le forçage des essais) passe outre la
    /// mémoire et la nature du modèle (dense ou mélange d'experts), jamais
    /// le pack, l'architecture ni un échec de la session.
    #[test]
    fn the_preference_overrides_the_memory_only() {
        let small = Facts {
            arch: Some("qwen3"),
            need: 6 * GIB,
            experts: false,
            ..big()
        };
        assert_eq!(decide(small), Verdict::Llama(Why::Fits));
        let forced = Facts {
            preference: Preference::Colibri,
            ..small
        };
        assert_eq!(decide(forced), Verdict::Colibri(Family::Qwen36));
        // Dense et plus gros que la mémoire : « Colibrì » choisi le prend
        // quand même (à l'utilisateur d'en juger), « Auto » non.
        let dense = Facts {
            need: 90 * GIB,
            ..small
        };
        assert_eq!(decide(dense), Verdict::Llama(Why::Dense));
        assert_eq!(
            decide(Facts {
                preference: Preference::Colibri,
                ..dense
            }),
            Verdict::Colibri(Family::Qwen36)
        );
        // Machine inconnue : le forçage suffit.
        assert_eq!(
            decide(Facts {
                capacity: None,
                ..forced
            }),
            Verdict::Colibri(Family::Qwen36)
        );
        assert_eq!(
            decide(Facts {
                pack: false,
                ..forced
            }),
            Verdict::Llama(Why::NoPack)
        );
        assert_eq!(
            decide(Facts {
                arch: Some("llama"),
                ..forced
            }),
            Verdict::Llama(Why::Unserved)
        );
        assert_eq!(
            decide(Facts {
                failed: true,
                ..forced
            }),
            Verdict::Llama(Why::Failed)
        );
        // « llama.cpp » choisi : même un mélange d'experts plus gros que la
        // mémoire, que « Auto » donnerait à Colibrì.
        assert_eq!(
            decide(Facts {
                preference: Preference::Llama,
                ..big()
            }),
            Verdict::Llama(Why::Preferred)
        );
        assert_eq!(
            decide(Facts {
                preference: Preference::Llama,
                ..small
            }),
            Verdict::Llama(Why::Preferred)
        );
    }

    /// La colonne de la base : trois valeurs, relues à l'identique ; une
    /// valeur inconnue n'est pas une préférence.
    #[test]
    fn the_preference_is_stored_by_name() {
        for (preference, stored) in [
            (Preference::Auto, "auto"),
            (Preference::Llama, "llama"),
            (Preference::Colibri, "colibri"),
        ] {
            assert_eq!(preference.stored(), stored);
            assert_eq!(Preference::from_stored(stored), Some(preference));
            // La page reçoit et envoie les mêmes mots.
            assert_eq!(
                serde_json::to_value(preference).unwrap(),
                serde_json::json!(stored)
            );
        }
        assert_eq!(Preference::from_stored("vulkan"), None);
        assert_eq!(Preference::from_stored(""), None);
    }
}
