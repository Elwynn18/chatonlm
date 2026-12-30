//! Familles de modèles servies par Colibrì, pour la version ÉPINGLÉE du
//! pack (2.5.0, `packaging/colibri.env`) : architecture GGUF
//! (`general.architecture`) → famille (le moteur qui la sert).
//!
//! À REFAIRE À CHAQUE CHANGEMENT D'ÉPINGLE : la table est recopiée du lot
//! « terminal » 2.5.0, de deux fichiers lus comme des données :
//! - `app/tools/gguf_import.py`, table `ARCHES` : les architectures GGUF que
//!   l'import sait lire, et le `model_type` que chacune écrit dans
//!   `config.json` ;
//! - `app/family_registry.py` : la famille (`id`) de chaque `model_type`,
//!   et son adaptateur de serveur (`has_gateway_adapter`, vrai pour
//!   toutes).
//!
//! Le serveur choisit la famille d'après `config.json` (écrit par
//! l'import), jamais d'après le GGUF : la table ne sert à l'app qu'à
//! décider AVANT l'import ([`super::route`]) et à reconnaître son serveur
//! (`/health` annonce `arch`, l'identifiant de la famille).
//!
//! Seules les familles de TEXTE y sont (pas d'image, de parole ni de
//! décision). Une architecture GGUF qui donne deux `model_type` selon le
//! fichier (`glm5-next`, `deepseek41`, `kimi-k3` : avec ou sans tour) reste
//! dans la même famille.

/// Famille de modèles de Colibrì 2.5.0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Qwen36,
    Qwen38,
    DeepseekV4,
    DeepseekV41,
    /// GLM « DSA » et Mistral Large 4.
    Glm,
    Glm53,
    Inkling,
    Kimi,
    Olmoe,
    Hy4Flash,
    Nemochonk,
    Ergo,
    Mimo,
}

impl Family {
    /// Identifiant de la famille chez Colibrì (`family_registry.py`, `id`) :
    /// c'est le champ `arch` de `/health`.
    pub fn id(self) -> &'static str {
        match self {
            Family::Qwen36 => "qwen36",
            Family::Qwen38 => "qwen38",
            Family::DeepseekV4 => "deepseek_v4",
            Family::DeepseekV41 => "deepseek_v41",
            Family::Glm => "glm",
            Family::Glm53 => "glm53",
            Family::Inkling => "inkling",
            Family::Kimi => "kimi",
            Family::Olmoe => "olmoe",
            Family::Hy4Flash => "hy4_flash",
            Family::Nemochonk => "nemochonk",
            Family::Ergo => "ergo",
            Family::Mimo => "mimo",
        }
    }
}

/// Architectures GGUF de `ARCHES` (2.5.0) et leur famille.
const TABLE: &[(&str, Family)] = &[
    ("qwen35moe", Family::Qwen36),
    ("qwen35", Family::Qwen36),
    ("qwen3moe", Family::Qwen36),
    ("qwen3", Family::Qwen36),
    ("flint", Family::Qwen36),
    ("muse-spark", Family::Qwen36),
    ("lfm3", Family::Qwen36),
    ("qwen4exp", Family::Qwen38),
    ("qwen4moe", Family::Qwen38),
    ("deepseek4", Family::DeepseekV4),
    ("deepseek41", Family::DeepseekV41),
    ("glm-dsa", Family::Glm),
    ("mistral-large4", Family::Glm),
    ("glm5-next", Family::Glm53),
    ("inkling", Family::Inkling),
    ("inkling2", Family::Inkling),
    ("inkling2_loop", Family::Inkling),
    ("kimi-k3", Family::Kimi),
    ("olmoe", Family::Olmoe),
    ("hy_v4_flash", Family::Hy4Flash),
    ("nemochonk", Family::Nemochonk),
    ("ergo", Family::Ergo),
    ("mimo2", Family::Mimo),
];

/// Famille qui sert l'architecture GGUF `arch` (texte exact de
/// `general.architecture`), ou `None` : Colibrì ne la sert pas.
pub fn family(arch: &str) -> Option<Family> {
    TABLE
        .iter()
        .find(|(name, _)| *name == arch)
        .map(|(_, family)| *family)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La table du contrat 119 § 3, architecture par architecture.
    #[test]
    fn each_architecture_of_the_pinned_version_has_its_family() {
        for arch in ["qwen4exp", "qwen4moe"] {
            assert_eq!(family(arch), Some(Family::Qwen38), "{arch}");
        }
        for arch in [
            "qwen35moe",
            "qwen35",
            "qwen3moe",
            "qwen3",
            "flint",
            "muse-spark",
            "lfm3",
        ] {
            assert_eq!(family(arch), Some(Family::Qwen36), "{arch}");
        }
        for arch in [
            "deepseek4",
            "deepseek41",
            "glm-dsa",
            "mistral-large4",
            "glm5-next",
            "inkling",
            "inkling2",
            "inkling2_loop",
            "kimi-k3",
            "olmoe",
            "hy_v4_flash",
            "nemochonk",
            "ergo",
            "mimo2",
        ] {
            assert!(family(arch).is_some(), "{arch}");
        }
        // Les 23 architectures de `ARCHES`, sans doublon.
        assert_eq!(TABLE.len(), 23);
        let names: std::collections::BTreeSet<_> = TABLE.iter().map(|(name, _)| name).collect();
        assert_eq!(names.len(), TABLE.len());
    }

    /// Une architecture que llama.cpp connaît mais pas Colibrì, une casse
    /// différente, un texte vide : jamais servis.
    #[test]
    fn an_unknown_architecture_has_none() {
        for arch in ["llama", "gemma3", "qwen2", "Qwen3", "qwen3 ", "", "qwen"] {
            assert_eq!(family(arch), None, "{arch:?}");
        }
    }

    /// `/health` annonce l'identifiant de la famille (`arch`).
    #[test]
    fn a_family_names_itself_like_the_server() {
        assert_eq!(Family::Qwen36.id(), "qwen36");
        assert_eq!(Family::Qwen38.id(), "qwen38");
        assert_eq!(Family::Glm.id(), "glm");
        assert_eq!(Family::Kimi.id(), "kimi");
        let ids: std::collections::BTreeSet<_> = TABLE.iter().map(|(_, f)| f.id()).collect();
        assert_eq!(ids.len(), 13);
    }
}
