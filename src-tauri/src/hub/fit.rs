//! Estimation de la mémoire d'un modèle et place dans la machine (34 § 9,
//! contrat § 6) : poids + cache de contexte + marge, comparés à la VRAM et à
//! la RAM.

use std::sync::LazyLock;

use regex::Regex;

use super::gguf::GgufFacts;
use super::types::{HubFit, HubGpu, HubHardware};

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;

/// Mémoire laissée au système (RAM).
const SYSTEM_RAM: u64 = 6 * GIB;
/// Part de la VRAM utilisable.
const VRAM_SHARE: f64 = 0.9;
/// Un mélange d'experts se lit sur le disque jusqu'à ce multiple de la
/// mémoire utilisable ([`capacity`]) : mesuré à 4 ou 5 jetons par seconde
/// (modèle de 76 Go, NVMe, contrat 119 § 4) ; au-delà, trop lent.
const DISK_FACTOR: u64 = 2;

/// Contexte minimal d'un modèle de vision chez Ollama.
const VISION_MIN_CONTEXT: u32 = 2048;

/// Contexte qu'Ollama choisit d'après la VRAM totale de tous les GPU, sans
/// réglage (routes.go:2211-2227).
pub fn default_context(vram_total: u64) -> u32 {
    if vram_total >= 47 * GIB {
        262_144
    } else if vram_total >= 23 * GIB {
        32_768
    } else {
        4_096
    }
}

/// Contexte d'un modèle : celui de la machine, plafonné au maximum du modèle,
/// au moins 2048 pour un modèle de vision.
pub fn model_context(machine: u32, model: Option<u32>, vision: bool) -> u32 {
    let mut context = match model.filter(|&m| m > 0) {
        Some(model) => machine.min(model),
        None => machine,
    };
    if vision {
        context = context.max(VISION_MIN_CONTEXT);
    }
    context
}

/// Taille estimée d'un dépôt dont on ne connaît aucune version
/// téléchargeable (les autres : `catalog::model`, d'après le libellé de la
/// version conseillée) : 0,64 octet par paramètre (Q4_K_M, 0,60 à 0,67
/// mesurés, 35 § 2.2), +30 % pour un modèle de vision (projecteur).
pub fn list_size(parameters: Option<u64>, vision: bool) -> Option<u64> {
    let parameters = u128::from(parameters.filter(|&p| p > 0)?);
    let size = if vision {
        parameters * 64 * 13 / 1000
    } else {
        parameters * 64 / 100
    };
    u64::try_from(size).ok()
}

/// Cache de contexte (octets) : lu dans l'en-tête GGUF couche par couche
/// ([`GgufFacts::kv_bytes`]), sinon estimé : `ctx × (100 Kio + 3,3 Kio ×
/// milliards de paramètres)`, réduit pour les architectures dont la plupart
/// des couches ne gardent pas tout le contexte ([`attention_share`]).
pub fn kv_cache(
    facts: Option<&GgufFacts>,
    parameters: Option<u64>,
    architecture: Option<&str>,
    context: u32,
) -> u64 {
    if let Some(bytes) = facts.and_then(|facts| facts.kv_bytes(context)) {
        return bytes;
    }
    // 3,3 Kio par milliard = 33 792 octets pour 10^10 paramètres.
    let per_token =
        u128::from(100 * KIB) + u128::from(parameters.unwrap_or(0)) * 33_792 / 10_000_000_000;
    let (part, whole) = attention_share(architecture.unwrap_or(""));
    u64::try_from(per_token * u128::from(context) * part / whole).unwrap_or(u64::MAX)
}

/// Part du cache d'un modèle classique, sans en-tête GGUF : une couche sur
/// quatre a de l'attention dans qwen35 et voisins (un tiers, avec l'état des
/// couches récurrentes), une sur huit dans minimax-01 ; cinq couches sur six
/// de Gemma 3 et 4 et une sur deux de Gemma 2 et gpt-oss ne gardent qu'une
/// fenêtre (llama.cpp b11232, voir `gguf.rs`).
fn attention_share(architecture: &str) -> (u128, u128) {
    match architecture {
        "qwen3next" | "qwen35" | "qwen35moe" | "qwen4exp" => (1, 3),
        "minimax-01" => (1, 8),
        "gemma3" | "gemma3n" | "gemma4" => (1, 5),
        "gemma2" | "gpt-oss" => (1, 2),
        _ => (1, 1),
    }
}

/// Marge : 0,5 Gio, plus le lot d'Ollama (768 Mio au-delà de 4096 jetons,
/// 2 Gio au-delà de 32768).
pub fn margin(context: u32) -> u64 {
    let batch = if context > 32_768 {
        2 * GIB
    } else if context > 4_096 {
        768 * MIB
    } else {
        0
    };
    GIB / 2 + batch
}

/// Mémoire nécessaire au chargement.
pub fn memory(weights: u64, kv: u64, context: u32) -> u64 {
    weights.saturating_add(kv).saturating_add(margin(context))
}

/// Mémoire utilisable par un modèle : 90 % de la VRAM totale des cartes plus
/// la RAM moins 6 Gio ; sans carte (ou VRAM inconnue), la RAM moins 6 Gio.
pub fn capacity(gpus: &[HubGpu], ram_total: u64) -> u64 {
    let ram = ram_total.saturating_sub(SYSTEM_RAM);
    usable_vram(gpus).saturating_add(ram)
}

/// 90 % de la VRAM totale des cartes (0 sans carte).
fn usable_vram(gpus: &[HubGpu]) -> u64 {
    let vram: u64 = gpus.iter().map(|gpu| gpu.vram_total).sum();
    (vram as f64 * VRAM_SHARE) as u64
}

/// Place d'un besoin de mémoire dans la machine : avec GPU, `Fits` sous 90 %
/// de la VRAM totale, `Partial` sous 90 % de la VRAM plus la RAM moins 6 Gio ;
/// sans GPU, `Fits` sous la RAM moins 6 Gio. Au-delà de cette mémoire
/// ([`capacity`]) et jusqu'à son double : `Disk` pour un mélange d'experts
/// (`experts` : peu de poids servent à chaque jeton, llama.cpp lit le reste
/// sur le disque à mesure), sinon `TooLarge` ; plus gros encore : `TooLarge`.
pub fn level(need: u64, hardware: &HubHardware, experts: bool) -> HubFit {
    let usable = usable_vram(&hardware.gpus);
    let capacity = capacity(&hardware.gpus, hardware.ram_total);
    if usable > 0 && need <= usable {
        // Avec carte : entièrement dessus.
        HubFit::Fits
    } else if need <= capacity {
        if usable > 0 {
            HubFit::Partial
        } else {
            HubFit::Fits
        }
    } else if experts && need <= capacity.saturating_mul(DISK_FACTOR) {
        HubFit::Disk
    } else {
        HubFit::TooLarge
    }
}

/// Taille annoncée d'un mélange d'experts dans un nom : « 30B-A3B » (dont
/// 3 milliards actifs) ou « 8x7B » (huit experts), comme les lit
/// `engine::auto::total_parameters`.
static EXPERTS_IN_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[^a-z0-9.])(?:\d+(?:\.\d+)?[bm]-a\d+(?:\.\d+)?[bm]|\d+x\d+(?:\.\d+)?[bm])(?:[^a-z0-9]|$)",
    )
    .expect("valid pattern")
});

/// Mélange d'experts d'après ce qu'on sait SANS l'en-tête GGUF (cartes des
/// listes du catalogue, modèles recommandés : Hugging Face ne donne pas
/// `<arch>.expert_count`) : architecture de llama.cpp nommée « …moe »
/// (`qwen3moe`, `qwen35moe`, `exaone-moe`…), ou taille annoncée d'un mélange
/// d'experts dans le nom (« Qwen3-30B-A3B », « Mixtral-8x7B »). Repli : un
/// mélange d'experts que ni l'architecture ni le nom ne disent reste
/// `TooLarge` dans les listes ; sa fiche, qui lit l'en-tête
/// ([`GgufFacts::mixture_of_experts`]), le montre alors `Disk`. La fiche
/// garde aussi cet indice ([`sparse_experts`]) : une carte `Disk` ne
/// devient `TooLarge` en l'ouvrant que si l'en-tête dit que tous les experts
/// servent à chaque jeton.
pub fn experts_hint(architecture: Option<&str>, name: &str) -> bool {
    architecture.is_some_and(|arch| arch.to_ascii_lowercase().ends_with("moe"))
        || EXPERTS_IN_NAME.is_match(name)
}

/// Mélange d'experts « creux » d'un modèle dont l'en-tête GGUF a peut-être
/// été lu (fiche du ModelHub, modèle installé) : ce que dit l'en-tête
/// ([`GgufFacts::mixture_of_experts`]), sinon l'indice du nom
/// ([`experts_hint`]). Un en-tête qui dit que TOUS les experts servent à
/// chaque jeton (`expert_used_count` ≥ `expert_count`) l'emporte sur le
/// nom : ce modèle est lu en entier, il n'est ni admis au niveau « lu sur
/// le disque » ni donné à Colibrì par la règle automatique.
pub fn sparse_experts(header: Option<&GgufFacts>, architecture: Option<&str>, name: &str) -> bool {
    match header {
        Some(header) if header.every_expert_used() => false,
        Some(header) if header.mixture_of_experts() => true,
        _ => experts_hint(architecture, name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::types::HubGpu;

    fn machine(vram_gib: &[u64], ram_gib: u64) -> HubHardware {
        HubHardware {
            gpus: vram_gib
                .iter()
                .map(|&vram| HubGpu {
                    name: "GPU".into(),
                    vram_total: vram * GIB,
                    vram_free: None,
                })
                .collect(),
            ram_total: ram_gib * GIB,
            ram_available: ram_gib * GIB / 2,
            context: 4096,
        }
    }

    #[test]
    fn the_default_context_follows_the_vram() {
        assert_eq!(default_context(0), 4096);
        assert_eq!(default_context(16 * GIB), 4096);
        // RTX 3090 : 24576 Mio annoncés.
        assert_eq!(default_context(24 * GIB), 32768);
        assert_eq!(default_context(23 * GIB), 32768);
        assert_eq!(default_context(48 * GIB), 262144);
        assert_eq!(model_context(32768, Some(8192), false), 8192);
        assert_eq!(model_context(32768, None, false), 32768);
        assert_eq!(model_context(1024, Some(8192), true), 2048);
        assert_eq!(model_context(4096, Some(0), false), 4096);
    }

    #[test]
    fn margins_and_estimates() {
        assert_eq!(margin(4096), GIB / 2);
        assert_eq!(margin(8192), GIB / 2 + 768 * MIB);
        assert_eq!(margin(32768), GIB / 2 + 768 * MIB);
        assert_eq!(margin(32769), GIB / 2 + 2 * GIB);
        assert_eq!(list_size(Some(8_000_000_000), false), Some(5_120_000_000));
        assert_eq!(list_size(Some(10_000_000_000), true), Some(8_320_000_000));
        assert_eq!(list_size(None, true), None);
        // Sans en-tête : 100 Kio + 3,3 Kio par milliard, par jeton.
        let kv = kv_cache(None, Some(10_000_000_000), None, 1000);
        assert_eq!(kv, ((100.0 + 33.0) * 1024.0 * 1000.0) as u64);
        // Architectures hybrides ou à fenêtre glissante : une part seulement.
        assert_eq!(
            kv_cache(None, Some(10_000_000_000), Some("qwen35"), 1000),
            kv / 3
        );
        assert_eq!(
            kv_cache(None, Some(10_000_000_000), Some("gemma4"), 1000),
            kv / 5
        );
        assert_eq!(
            kv_cache(None, Some(10_000_000_000), Some("llama"), 1000),
            kv
        );
        let facts = GgufFacts {
            architecture: Some("qwen3".into()),
            block_count: Some(28),
            head_count_kv: Some(8),
            key_length: Some(128),
            ..Default::default()
        };
        assert_eq!(kv_cache(Some(&facts), None, None, 32768), 3584 * MIB);
    }

    #[test]
    fn levels_with_and_without_gpu() {
        let rtx = machine(&[24], 32);
        assert_eq!(level(20 * GIB, &rtx, false), HubFit::Fits);
        assert_eq!(level(22 * GIB, &rtx, false), HubFit::Partial);
        assert_eq!(level(21 * GIB + 26 * GIB, &rtx, false), HubFit::Partial);
        assert_eq!(level(50 * GIB, &rtx, false), HubFit::TooLarge);
        // Deux GPU : VRAM additionnée.
        assert_eq!(
            level(40 * GIB, &machine(&[24, 24], 32), false),
            HubFit::Fits
        );
        // Sans GPU : la RAM moins 6 Gio.
        let cpu = machine(&[], 16);
        assert_eq!(level(10 * GIB, &cpu, false), HubFit::Fits);
        assert_eq!(level(11 * GIB, &cpu, false), HubFit::TooLarge);
        // Petite machine.
        assert_eq!(level(GIB, &machine(&[], 4), false), HubFit::TooLarge);
        // Un mélange d'experts qui tient garde le même niveau.
        assert_eq!(level(20 * GIB, &rtx, true), HubFit::Fits);
        assert_eq!(level(22 * GIB, &rtx, true), HubFit::Partial);
        assert_eq!(level(10 * GIB, &cpu, true), HubFit::Fits);
    }

    #[test]
    fn beyond_memory_only_a_mixture_of_experts_is_read_from_disk() {
        // 24 Gio de VRAM, 32 de RAM : 21,6 + 26 = 47,6 Gio utilisables.
        let rtx = machine(&[24], 32);
        let memory = capacity(&rtx.gpus, rtx.ram_total);
        assert_eq!(memory, (24.0 * 0.9 * GIB as f64) as u64 + 26 * GIB);
        assert_eq!(level(memory, &rtx, true), HubFit::Partial);
        assert_eq!(level(memory + 1, &rtx, true), HubFit::Disk);
        assert_eq!(level(memory + 1, &rtx, false), HubFit::TooLarge);
        // Jusqu'au double de la mémoire, pas au-delà.
        assert_eq!(level(2 * memory, &rtx, true), HubFit::Disk);
        assert_eq!(level(2 * memory + 1, &rtx, true), HubFit::TooLarge);
        // Sans carte : la même règle sur la RAM moins 6 Gio.
        let cpu = machine(&[], 16);
        assert_eq!(capacity(&cpu.gpus, cpu.ram_total), 10 * GIB);
        assert_eq!(level(10 * GIB + 1, &cpu, true), HubFit::Disk);
        assert_eq!(level(20 * GIB, &cpu, true), HubFit::Disk);
        assert_eq!(level(20 * GIB + 1, &cpu, true), HubFit::TooLarge);
        assert_eq!(level(20 * GIB, &cpu, false), HubFit::TooLarge);
        // Carte dont la VRAM est inconnue (0) : comme sans carte.
        let unknown = machine(&[0], 16);
        assert_eq!(level(10 * GIB, &unknown, true), HubFit::Fits);
        assert_eq!(level(15 * GIB, &unknown, true), HubFit::Disk);
        // Machine sans mémoire libre pour un modèle : rien ne se lit.
        assert_eq!(level(GIB, &machine(&[], 4), true), HubFit::TooLarge);
    }

    /// En-tête lu : il l'emporte quand il dit que tous les experts servent
    /// (`expert_used_count`) ; sans cette clé, comme avant (l'en-tête ou le
    /// nom).
    #[test]
    fn a_header_whose_experts_are_all_used_overrides_the_name() {
        let header = |count, used| GgufFacts {
            expert_count: count,
            expert_used_count: used,
            ..Default::default()
        };
        let (moe_arch, moe_name) = (Some("qwen3moe"), "Qwen3-30B-A3B-GGUF");
        // Tous servent : ni l'architecture ni le nom n'y changent rien.
        let all = header(Some(8), Some(8));
        assert!(!sparse_experts(Some(&all), moe_arch, moe_name));
        assert!(!sparse_experts(Some(&all), Some("qwen3"), "Qwen3-8B-GGUF"));
        // Une partie seulement : creux, quel que soit le nom.
        let some = header(Some(128), Some(8));
        assert!(sparse_experts(Some(&some), Some("qwen3"), "Qwen3-8B-GGUF"));
        // Sans `expert_used_count` : comportement d'avant.
        let unknown = header(Some(128), None);
        assert!(sparse_experts(Some(&unknown), Some("qwen3"), "x"));
        let none = header(Some(0), None);
        assert!(sparse_experts(Some(&none), moe_arch, "x"));
        assert!(sparse_experts(Some(&none), None, moe_name));
        assert!(!sparse_experts(Some(&none), Some("qwen3"), "Qwen3-8B-GGUF"));
        // Sans en-tête : l'indice du nom.
        assert!(sparse_experts(None, moe_arch, "x"));
        assert!(!sparse_experts(None, Some("qwen3"), "Qwen3-8B-GGUF"));
    }

    #[test]
    fn a_mixture_of_experts_is_told_by_its_architecture_or_its_name() {
        assert!(experts_hint(Some("qwen3moe"), "Qwen3-Whatever-GGUF"));
        assert!(experts_hint(Some("exaone-moe"), "x"));
        assert!(experts_hint(Some("qwen3"), "Qwen3-30B-A3B-Instruct-GGUF"));
        assert!(experts_hint(None, "Qwen3.5-35B-A3.5B-GGUF"));
        assert!(experts_hint(None, "Mixtral-8x7B-Instruct-v0.1-GGUF"));
        assert!(experts_hint(None, "model_2x1.5b.gguf"));
        assert!(experts_hint(None, "30B-A3B"));
        // Modèles denses, ou tailles qui ressemblent sans en être.
        assert!(!experts_hint(Some("qwen3"), "Qwen3-8B-GGUF"));
        assert!(!experts_hint(None, "Qwen3-30B-Instruct-GGUF"));
        assert!(!experts_hint(None, "gemma-3-27b-it-qat-GGUF"));
        assert!(!experts_hint(Some("llama"), "Llama-3.3-70B-Abliterated"));
        assert!(!experts_hint(None, "model-1024x768-8B"));
        assert!(!experts_hint(None, "v2.30B-A3B"));
    }
}
