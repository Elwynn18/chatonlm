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
//!    contexte, marge). Machine inconnue : llama.cpp.
//!
//! Le réglage par modèle « Moteur : Auto / llama.cpp / Colibrì » ([`Preference`])
//! a sa place ici mais pas encore d'interface : le moteur donne toujours
//! [`Preference::Auto`]. Les essais forcent Colibrì pour un petit modèle par
//! `CHATONLM_COLIBRI_FORCE=1` ([`forced`], builds de débogage ou `e2e`
//! seulement), qui vaut un réglage « Colibrì ».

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

/// Réglage par modèle (interface à venir).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preference {
    /// La règle du contrat.
    #[default]
    Auto,
    /// Toujours llama.cpp.
    #[allow(dead_code, reason = "réglage par modèle : interface du lot suivant")]
    Llama,
    /// Colibrì dès qu'il sait servir le modèle, même s'il tient en mémoire.
    Colibri,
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
            Some(capacity) if facts.need > capacity => Verdict::Colibri(family),
            Some(_) => Verdict::Llama(Why::Fits),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    /// Modèle de 76 Gio d'une architecture servie, machine de 24 Gio de VRAM
    /// et 64 Gio de RAM (capacité : 21,6 + 58 = 79,6 Gio), pack prêt.
    fn big() -> Facts<'static> {
        Facts {
            pack: true,
            arch: Some("qwen4exp"),
            need: 90 * GIB,
            capacity: Some(79 * GIB),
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
    /// mémoire, jamais le pack, l'architecture ni un échec de la session.
    #[test]
    fn the_preference_overrides_the_memory_only() {
        let small = Facts {
            arch: Some("qwen3"),
            need: 6 * GIB,
            ..big()
        };
        assert_eq!(decide(small), Verdict::Llama(Why::Fits));
        let forced = Facts {
            preference: Preference::Colibri,
            ..small
        };
        assert_eq!(decide(forced), Verdict::Colibri(Family::Qwen36));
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
        // « llama.cpp » choisi : même un modèle plus gros que la mémoire.
        assert_eq!(
            decide(Facts {
                preference: Preference::Llama,
                ..big()
            }),
            Verdict::Llama(Why::Preferred)
        );
    }
}
