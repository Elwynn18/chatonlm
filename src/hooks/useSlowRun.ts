// Lenteur du modèle choisi dans une conversation (escargot de la zone de
// saisie, propre à ChatonLM) : modèles du moteur relus toutes les 5 s tant
// que la zone est affichée, mis à jour à chaque changement annoncé par le
// moteur (événement `engine-models`, useEngineModelEvents) et après chaque
// chargement ou déchargement (invalidation de runningModelsKey, qui couvre
// cette clé). Aussi l'avis de la note « Loading model... » : le modèle en
// de la conversation, en cours de chargement, est plus gros que la mémoire et
// lu sur un disque qui n'est pas un SSD NVMe (useSlowDiskLoad).

import { useQuery } from "@tanstack/react-query";
import { runningModelsKey } from "@/hooks/useRunningModels";
import { runningModels } from "@/lib/ipc";
import { sameModel } from "@/lib/modelNames";
import { type SlowRun, slowRun } from "@/lib/runningModels";

export const SLOW_RUN_INTERVAL_MS = 5000;

/** Lenteur de `model` ; null : rien à signaler. */
export function useSlowRun(model: string | null): SlowRun | null {
  const query = useQuery({
    queryKey: [...runningModelsKey, "chat"],
    queryFn: runningModels,
    refetchInterval: SLOW_RUN_INTERVAL_MS,
    enabled: model !== null,
    retry: false,
  });
  if (model === null || !query.data) return null;
  return slowRun(query.data, model);
}

/**
 * Vrai si `model` (celui de la conversation affichée), en cours de
 * chargement dans le moteur, est lu sur un disque lent (`slowDisk` du
 * moteur : plus gros que la mémoire, dossier des modèles sur un SSD d'un
 * autre bus ou un disque dur). Un AUTRE modèle en cours de chargement (une
 * autre conversation, un bot, l'Étude) ne compte pas : l'avis serait
 * attribué au mauvais modèle. `null` : jamais. À n'appeler que
 * pendant un chargement (SlowDiskNotice, monté sous « Loading model... ») :
 * la liste est lue au montage, puis l'événement du moteur la met à jour.
 */
export function useSlowDiskLoad(model: string | null): boolean {
  const query = useQuery({
    queryKey: [...runningModelsKey, "chat"],
    queryFn: runningModels,
    refetchInterval: SLOW_RUN_INTERVAL_MS,
    retry: false,
  });
  if (model === null) return false;
  return (query.data ?? []).some(
    (each) =>
      each.state === "loading" &&
      each.slowDisk !== null &&
      sameModel(each.id, model),
  );
}
