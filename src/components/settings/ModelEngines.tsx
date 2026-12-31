// Carte « Engine » de l'onglet Models des réglages (propre à ChatonLM) :
// moteur choisi par modèle, « Auto », « llama.cpp » ou « Colibrì ». Montrée
// seulement quand le pack Colibrì est installé ET activé (état du pack, suivi
// par l'événement du moteur : useColibriStatus ; coupé, Colibrì ne sert aucun
// modèle et le choix n'aurait pas d'effet) et pour les modèles installés dont l'architecture est servie par Colibrì (liste donnée
// par le moteur : la table des architectures n'est pas recopiée ici). Chaque
// choix est enregistré aussitôt (« Saved » de la page) ; le moteur décharge
// alors le modèle s'il est en mémoire et libre, pour qu'il soit relancé par
// le bon moteur : la liste des modèles chargés est relue. Un refus est dit
// sous la ligne, et le choix revient à la valeur enregistrée.

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import type { ModelEnginePreference } from "@/bindings/ModelEnginePreference";
import { ModelLabel } from "@/components/ModelLabel";
import { useColibriStatus } from "@/hooks/useColibriStatus";
import { runningModelsKey } from "@/hooks/useRunningModels";
import { type TFunction, useT } from "@/i18n";
import { modelEnginesKey } from "@/lib/engine";
import { errorMessage, modelEngines, setModelEngine } from "@/lib/ipc";
import { shortModelName } from "@/lib/modelNames";

const MUTED = "text-sm/6 text-zinc-500 dark:text-zinc-400";
const SELECT =
  "h-9 w-40 flex-none rounded-lg border border-neutral-300 bg-white pr-7 pl-2 text-sm text-neutral-900 outline-none focus-visible:border-accent-fg focus-visible:ring-2 focus-visible:ring-accent-fg/40 disabled:opacity-50 dark:border-neutral-700 dark:bg-neutral-800 dark:text-neutral-100";
const ALERT = "text-xs break-words text-red-600 dark:text-red-400";

/** Les trois choix, dans l'ordre montré. */
const CHOICES: readonly ModelEnginePreference[] = ["auto", "llama", "colibri"];

function choiceLabel(t: TFunction, choice: ModelEnginePreference): string {
  switch (choice) {
    case "auto":
      return t("settings.models.engine.auto");
    case "llama":
      return t("settings.models.engine.llama");
    case "colibri":
      return t("settings.models.engine.colibri");
  }
}

/** Échec d'un choix, écrit au rendu dans la langue affichée. */
interface Failure {
  model: string;
  message: string;
}

export function ModelEngines({
  onSaved,
}: {
  /** Un choix est enregistré (« Saved » de la page). */
  onSaved: () => void;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const titleId = useId();
  const descriptionId = useId();
  const pack = useColibriStatus();
  // Installé et activé : pack coupé, la carte part (rien à régler).
  const installed =
    pack.data?.supported === true &&
    pack.data.phase === "installed" &&
    pack.data.enabled;
  const engines = useQuery({
    queryKey: modelEnginesKey,
    queryFn: modelEngines,
    enabled: installed,
  });
  // Choix en attente de la réponse du moteur, par modèle.
  const [pending, setPending] = useState<
    Readonly<Record<string, ModelEnginePreference>>
  >({});
  const [failure, setFailure] = useState<Failure | null>(null);

  if (!installed) return null;
  if (engines.isError) {
    return (
      <section
        aria-labelledby={titleId}
        data-testid="model-engines"
        className="overflow-hidden rounded-xl bg-white dark:bg-neutral-800"
      >
        <div className="space-y-2 p-4">
          <h2
            id={titleId}
            className="text-sm/6 font-medium text-zinc-950 dark:text-white"
          >
            {t("settings.models.engine.title")}
          </h2>
          <p role="alert" data-testid="model-engines-error" className={ALERT}>
            {t("settings.models.engine.reachError", {
              message: errorMessage(engines.error),
            })}
          </p>
        </div>
      </section>
    );
  }
  // Aucun modèle installé que Colibrì sache servir : rien à régler.
  if (!engines.data || engines.data.length === 0) return null;

  const choose = async (model: string, engine: ModelEnginePreference) => {
    setFailure(null);
    setPending((current) => ({ ...current, [model]: engine }));
    try {
      await setModelEngine(model, engine);
      onSaved();
    } catch (cause) {
      setFailure({ model, message: errorMessage(cause) });
    }
    // Le choix enregistré, et les modèles chargés (le modèle est déchargé).
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: modelEnginesKey }),
      queryClient.invalidateQueries({ queryKey: runningModelsKey }),
    ]);
    setPending((current) => {
      const next = { ...current };
      delete next[model];
      return next;
    });
  };

  return (
    <section
      aria-labelledby={titleId}
      data-testid="model-engines"
      className="overflow-hidden rounded-xl bg-white dark:bg-neutral-800"
    >
      <div className="space-y-3 p-4">
        <div>
          <h2
            id={titleId}
            className="text-sm/6 font-medium text-zinc-950 dark:text-white"
          >
            {t("settings.models.engine.title")}
          </h2>
          <p id={descriptionId} className={MUTED}>
            {t("settings.models.engine.description")}{" "}
            {t("settings.models.engine.reload")}
          </p>
        </div>
        {/* Séparateurs par bordure sur chaque ligne : la classe de
            séparation de Tailwind est interdite (check-bundle.mjs). */}
        <ul>
          {engines.data.map(({ model, engine }) => (
            <li
              key={model}
              data-testid="model-engine"
              data-model={model}
              className="border-t border-zinc-950/5 py-3 first:border-t-0 first:pt-0 last:pb-0 dark:border-white/10"
            >
              <div className="flex items-center justify-between gap-4">
                <span
                  className="min-w-0 text-sm/6 text-zinc-950 dark:text-white"
                  title={model}
                >
                  <ModelLabel model={model} />
                </span>
                <select
                  data-testid="model-engine-select"
                  className={SELECT}
                  aria-label={t("settings.models.engine.label", {
                    model: shortModelName(model),
                  })}
                  aria-describedby={descriptionId}
                  value={pending[model] ?? engine}
                  disabled={model in pending}
                  onChange={(event) =>
                    void choose(
                      model,
                      event.target.value as ModelEnginePreference,
                    )
                  }
                >
                  {CHOICES.map((choice) => (
                    <option key={choice} value={choice}>
                      {choiceLabel(t, choice)}
                    </option>
                  ))}
                </select>
              </div>
              {failure?.model === model && (
                <p
                  role="alert"
                  data-testid="model-engine-error"
                  className={`mt-1 ${ALERT}`}
                >
                  {t("settings.models.engine.saveError", {
                    model: shortModelName(model),
                    message: failure.message,
                  })}
                </p>
              )}
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}
