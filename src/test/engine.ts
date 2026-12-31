// Faux moteur llama.cpp pour le simulateur (essais vitest seulement, lot
// L5b) : état du moteur (Vulkan, NVIDIA GeForce RTX 3090, llama.cpp v0.9.0 par
// défaut), dossier des journaux, dossier des modèles et son changement.
// `engine_status`, `open_engine_logs` et `engine_models_dir` rendent ce qui
// est réglé ; `pick_models_folder` prend le prochain choix de `picks` (vide :
// annulé, null) ; `change_engine_models_dir` émet sur son canal `total` puis
// `progress` (octets des modèles s'ils sont déplacés), change le dossier et
// rend son bilan (`moved`), ou, `hold` vrai, attend que l'essai le termine
// (`held` : arguments, canal, `finish`, `fail`). Une panne d'une commande se
// force par `failures` (erreur du moteur, par nom de commande). Un
// changement accepté décharge les modèles (`onAccepted`), comme le moteur.
// Pack CUDA (lot L1b) : `cuda_status` rend `cuda` (sans carte NVIDIA par
// défaut : section cachée) ; `cuda_install`, `cuda_cancel`,
// `cuda_set_enabled` et `cuda_remove` ne font que répondre (l'essai change
// `cuda` et émet `engine-cuda` lui-même).
// Pack Colibrì : `colibri_status` rend `colibri` (système sans pack par
// défaut : section cachée) ; `colibri_install`, `colibri_cancel`,
// `colibri_set_enabled` et `colibri_remove` ne font que répondre (l'essai
// change `colibri` et émet `engine-colibri` lui-même) ; `colibri_failures`
// rend `colibriFailures`. Moteur par modèle : `model_engines` rend
// `modelEngines`, `set_model_engine` y écrit et note l'appel
// (`engineChoices`).

import type { AppError } from "@/bindings/AppError";
import type { ColibriFailure } from "@/bindings/ColibriFailure";
import type { ColibriStatus } from "@/bindings/ColibriStatus";
import type { CudaStatus } from "@/bindings/CudaStatus";
import type { EngineModelsDir } from "@/bindings/EngineModelsDir";
import type { EngineStatus } from "@/bindings/EngineStatus";
import type { FolderMoved } from "@/bindings/FolderMoved";
import type { ModelEngine } from "@/bindings/ModelEngine";
import type { Args, FakeChannel, Simulator } from "@/test/simulator";

/** Dossier des modèles par défaut (`<données>/models`). */
export const DEFAULT_MODELS_DIR =
  "/home/user/.local/share/com.chatonlm.chatonlm/models";

/** Dossier des journaux du moteur. */
export const ENGINE_LOGS_DIR =
  "/home/user/.local/share/com.chatonlm.chatonlm/logs";

/** Carte graphique du faux moteur. */
export const ENGINE_GPU = "NVIDIA GeForce RTX 3090";

/** Version de llama.cpp livrée (`packaging/llama.env`). */
export const ENGINE_VERSION = "v0.9.0+chatonlm.1b94fcb0b0db";

const GIB = 1024 ** 3;

/** État du pack CUDA du faux moteur : aucune carte NVIDIA (section cachée). */
export function noCuda(): CudaStatus {
  return {
    compat: "noNvidia",
    gpuName: null,
    driver: null,
    driverMin: 580,
    compute: null,
    computeMin: "7.5",
    phase: "absent",
    completedBytes: 0,
    totalBytes: 0,
    downloadBytes: 1.1 * GIB,
    installedBytes: null,
    stale: false,
    enabled: true,
    active: false,
    error: null,
    fallback: null,
    eulaUrl: "https://docs.nvidia.com/cuda/eula/index.html",
  };
}

/** Taille des deux archives de Colibrì 2.5.0 pour Linux (épingles). */
export const COLIBRI_DOWNLOAD_BYTES = 99_142_724 + 20_160_066;

/** État du pack Colibrì du faux moteur : système sans pack (section cachée). */
export function noColibri(): ColibriStatus {
  return {
    supported: false,
    phase: "absent",
    completedBytes: 0,
    totalBytes: 0,
    downloadBytes: COLIBRI_DOWNLOAD_BYTES,
    version: "2.5.0",
    installedBytes: null,
    stale: false,
    enabled: true,
    active: false,
    error: null,
    errorDetail: null,
    homepage: "https://github.com/JustVugg/colibri",
  };
}

/** Changement du dossier retenu par l'essai (`hold`). */
export interface HeldChange {
  args: { path: string; moveModels: boolean };
  /** Canal de progression de la commande. */
  channel: FakeChannel;
  /** Termine le changement (bilan par défaut complété par `moved`). */
  finish(moved?: Partial<FolderMoved>): void;
  /** Échec du moteur (refus, panne). */
  fail(error: AppError): void;
}

export interface FakeEngine {
  /** Rendu par engine_status. */
  status: EngineStatus;
  /** Rendu par engine_models_dir ; changé par un changement réussi. */
  modelsDir: EngineModelsDir;
  /** Rendu par cuda_status. */
  cuda: CudaStatus;
  /** Rendu par colibri_status. */
  colibri: ColibriStatus;
  /** Rendu par colibri_failures (échecs de Colibrì de la session). */
  colibriFailures: ColibriFailure[];
  /**
   * Rendu par model_engines (modèles que Colibrì sait servir, moteur de
   * chacun) ; changé par set_model_engine.
   */
  modelEngines: ModelEngine[];
  /** Appels de set_model_engine, dans l'ordre. */
  engineChoices: ModelEngine[];
  /** Prochains choix du sélecteur de dossier (vide : annulé). */
  picks: (string | null)[];
  /** Bilan d'un changement réussi, en plus de celui par défaut. */
  moved: Partial<FolderMoved>;
  /** Vrai : change_engine_models_dir attend l'essai (`held`). */
  hold: boolean;
  /** Changements retenus, dans l'ordre. */
  held: HeldChange[];
  /** Erreur (panne, refus) renvoyée par une commande, par nom. */
  failures: Map<string, AppError>;
  /**
   * Appelé quand un changement est accepté : le moteur décharge alors
   * lui-même les modèles (faux backend : `running` vidé). Jamais sur un
   * refus.
   */
  onAccepted: (() => void) | null;
}

/** Bilan d'un changement : dossier, modèles renommés ou copiés. */
function movedTo(
  path: string,
  dir: EngineModelsDir,
  move: boolean,
  overrides: Partial<FolderMoved>,
): FolderMoved {
  return {
    path,
    renamed: 0,
    copied: move ? dir.models : 0,
    cleanupFailed: false,
    ...overrides,
  };
}

export function fakeEngine(simulator: Simulator): FakeEngine {
  const engine: FakeEngine = {
    status: {
      available: true,
      version: ENGINE_VERSION,
      backend: "vulkan",
      gpuName: ENGINE_GPU,
      cpuFallback: false,
      logsDir: ENGINE_LOGS_DIR,
    },
    modelsDir: {
      path: DEFAULT_MODELS_DIR,
      isDefault: true,
      freeBytes: 120 * GIB,
      disk: "nvme",
      models: 3,
      bytes: 9.5 * GIB,
    },
    cuda: noCuda(),
    colibri: noColibri(),
    colibriFailures: [],
    modelEngines: [],
    engineChoices: [],
    picks: [],
    moved: {},
    hold: false,
    held: [],
    failures: new Map(),
    onAccepted: null,
  };

  function failure(command: string) {
    const error = engine.failures.get(command);
    if (error) throw error;
  }

  /** Le dossier change : modèles gardés s'ils sont déplacés. */
  function applyChange(path: string, move: boolean) {
    engine.modelsDir = {
      ...engine.modelsDir,
      path,
      isDefault: path === DEFAULT_MODELS_DIR,
      ...(move ? {} : { models: 0, bytes: 0 }),
    };
  }

  simulator.handle("engine_status", () => {
    failure("engine_status");
    return engine.status;
  });

  simulator.handle("open_engine_logs", () => {
    failure("open_engine_logs");
    return null;
  });

  simulator.handle("cuda_status", () => {
    failure("cuda_status");
    return engine.cuda;
  });

  for (const command of [
    "cuda_install",
    "cuda_cancel",
    "cuda_set_enabled",
    "cuda_remove",
  ]) {
    simulator.handle(command, () => {
      failure(command);
      return null;
    });
  }

  simulator.handle("colibri_status", () => {
    failure("colibri_status");
    return engine.colibri;
  });

  simulator.handle("colibri_failures", () => {
    failure("colibri_failures");
    return engine.colibriFailures;
  });

  simulator.handle("model_engines", () => {
    failure("model_engines");
    return engine.modelEngines;
  });

  simulator.handle("set_model_engine", (args: Args) => {
    const choice = {
      model: args.model as string,
      engine: args.engine as ModelEngine["engine"],
    };
    engine.engineChoices.push(choice);
    failure("set_model_engine");
    engine.modelEngines = engine.modelEngines.map((each) =>
      each.model === choice.model ? choice : each,
    );
    return null;
  });

  for (const command of [
    "colibri_install",
    "colibri_cancel",
    "colibri_set_enabled",
    "colibri_remove",
  ]) {
    simulator.handle(command, () => {
      failure(command);
      return null;
    });
  }

  simulator.handle("engine_models_dir", () => {
    failure("engine_models_dir");
    return engine.modelsDir;
  });

  simulator.handle("pick_models_folder", () => {
    failure("pick_models_folder");
    return engine.picks.length > 0 ? engine.picks.shift() : null;
  });

  simulator.handle("change_engine_models_dir", async (args: Args) => {
    failure("change_engine_models_dir");
    const path = args.path;
    const moveModels = args.moveModels;
    if (typeof path !== "string" || typeof moveModels !== "boolean") {
      throw simulator.fail(
        `change_engine_models_dir: bad arguments ${JSON.stringify(args)}`,
      );
    }
    const channel = simulator.channel(args.onEvent);
    const before = engine.modelsDir;
    engine.onAccepted?.();
    if (engine.hold) {
      return new Promise<FolderMoved>((resolve, reject) => {
        engine.held.push({
          args: { path, moveModels },
          channel,
          finish(moved = {}) {
            applyChange(path, moveModels);
            resolve(movedTo(path, before, moveModels, moved));
          },
          fail: reject,
        });
      });
    }
    if (moveModels && before.bytes > 0) {
      await channel.send({ kind: "total", bytes: before.bytes });
      await channel.send({ kind: "progress", done: before.bytes });
    }
    applyChange(path, moveModels);
    return movedTo(path, before, moveModels, engine.moved);
  });

  return engine;
}
