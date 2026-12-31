// Settings › General, ligne « Engine », propre à ChatonLM : section
// « Colibrì » (pack facultatif, sous la section CUDA, même présentation).
// Colibrì est un moteur TIERS (Vincenzo Fornaro, Apache-2.0) pour les
// modèles plus gros que la mémoire, téléchargé depuis la page de publication
// de son auteur, aux binaires non signés : la section le dit, donne sa
// taille (celle des épingles du système, lue dans l'état), ce qu'un modèle
// servi par Colibrì ne fait pas (conversation seulement) et un lien vers le
// projet, puis demande l'accord (case à cocher) avant d'installer.
// Ensuite : progression et annulation, vérification, interrupteur
// « Use Colibrì », version et taille, « Remove ». Tant qu'une de ces
// actions attend la réponse du moteur, l'interrupteur et les boutons qui en
// lancent une sont désactivés (un second clic ne lance pas une seconde
// installation ni un second retrait). Les échecs arrivent par
// code (`ColibriError`), traduits ici ; le détail technique du moteur est
// montré à part, tel quel. État suivi par l'événement `engine-colibri`.
// Sous le pack installé : les modèles que Colibrì n'a pas pu lancer pendant
// cette session (servis depuis par le moteur intégré), chacun avec le détail
// technique du moteur, montré tel quel et jamais comparé (sans détail : une
// phrase sans raison, jamais le code interne du moteur) ; relus à chaque
// changement des modèles du moteur (événement `engine-models`, émis au
// repli) et de l'état du pack (réactivé ou retiré : la liste est vidée).
// Rien n'est montré sur un système sans pack.

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState } from "react";
import type { ColibriError } from "@/bindings/ColibriError";
import type { ColibriFailure } from "@/bindings/ColibriFailure";
import type { ColibriStatus } from "@/bindings/ColibriStatus";
import { BUTTON, ERROR, MUTED } from "@/components/settings/engineStyles";
import { Switch } from "@/components/settings/Row";
import { type TFunction, useT } from "@/i18n";
import { formatBytes, formatPercent } from "@/i18n/format";
import { colibriFailuresKey, colibriStatusKey } from "@/lib/engine";
import {
  colibriCancel,
  colibriFailures,
  colibriInstall,
  colibriRemove,
  colibriSetEnabled,
  colibriStatus,
  errorMessage,
  listenColibriStatus,
  listenEngineModels,
  openExternal,
} from "@/lib/ipc";
import { shortModelName } from "@/lib/modelNames";

const LINK =
  "mt-1 text-sm font-medium text-accent-fg underline underline-offset-2";

/** Phrase d'un échec, d'après son code (jamais d'après un texte du moteur). */
function colibriErrorText(
  t: TFunction,
  code: ColibriError,
  detail: string | null,
): string {
  switch (code) {
    case "network":
      return t("settings.engine.colibri.errors.network");
    case "checksum":
      return t("settings.engine.colibri.errors.checksum");
    case "space":
      return t("settings.engine.colibri.errors.space");
    case "extraction":
      return t("settings.engine.colibri.errors.extraction");
    case "verification":
      return t("settings.engine.colibri.errors.verification");
    case "missingLibrary":
      return t("settings.engine.colibri.errors.missingLibrary", {
        library: detail ?? "libgomp.so.1",
      });
    case "cancelled":
      return t("settings.engine.colibri.errors.cancelled");
    case "io":
      return t("settings.engine.colibri.errors.io");
  }
}

/**
 * Suit l'état du pack (événement `engine-colibri`) dans le cache, et fait
 * relire les échecs de la session quand il change ou quand la liste des
 * modèles du moteur change (un repli sur le moteur intégré l'annonce).
 */
function useColibriEvents() {
  const queryClient = useQueryClient();
  useEffect(() => {
    let active = true;
    const stops: (() => void)[] = [];
    const keep = (unlisten: () => void) => {
      if (active) stops.push(unlisten);
      else unlisten();
    };
    const failed = (error: unknown) =>
      console.error("Failed to listen for the Colibrì pack:", error);
    const reread = () =>
      void queryClient.invalidateQueries({ queryKey: colibriFailuresKey });
    listenColibriStatus((status) => {
      queryClient.setQueryData(colibriStatusKey, status);
      reread();
    }).then(keep, failed);
    listenEngineModels(reread).then(keep, failed);
    return () => {
      active = false;
      for (const stop of stops) stop();
    };
  }, [queryClient]);
}

/** Section « Colibrì » : rien sur un système sans pack. */
export function ColibriSection() {
  const t = useT();
  useColibriEvents();
  const { data: status, error } = useQuery({
    queryKey: colibriStatusKey,
    queryFn: colibriStatus,
  });
  const titleId = useId();
  if (error) {
    return (
      <p role="alert" className={`mt-3 ${ERROR}`}>
        {t("settings.engine.colibri.statusError", {
          message: errorMessage(error),
        })}
      </p>
    );
  }
  if (!status?.supported) return null;
  return (
    <section
      aria-labelledby={titleId}
      data-testid="engine-colibri"
      className="mt-4 border-t border-neutral-200 pt-3 dark:border-neutral-700"
    >
      <h3
        id={titleId}
        className="text-sm font-medium text-neutral-800 dark:text-neutral-200"
      >
        {t("settings.engine.colibri.title")}
      </h3>
      <ColibriBody status={status} />
      <SessionFailures />
    </section>
  );
}

/**
 * Modèles que Colibrì n'a pas pu lancer pendant cette session, avec le
 * détail technique du moteur (sans détail : la phrase sans raison, le code
 * du moteur n'est pas un texte à lire) ; rien sans
 * échec, ni tant que la liste n'est pas lue (une lecture en échec ne montre
 * rien : l'état du pack dit déjà ses propres pannes).
 */
function SessionFailures() {
  const t = useT();
  const { data } = useQuery({
    queryKey: colibriFailuresKey,
    queryFn: colibriFailures,
    retry: false,
  });
  if (!data || data.length === 0) return null;
  return (
    <div data-testid="engine-colibri-failures" className="mt-2">
      <ul className="space-y-1">
        {data.map((failure: ColibriFailure) => (
          <li
            key={failure.model}
            data-testid="engine-colibri-failure"
            data-model={failure.model}
            className="text-xs break-words text-neutral-600 dark:text-neutral-300"
          >
            {failure.detail === ""
              ? t("settings.engine.colibri.sessionFailureNoDetail", {
                  model: shortModelName(failure.model),
                })
              : t("settings.engine.colibri.sessionFailure", {
                  model: shortModelName(failure.model),
                  detail: failure.detail,
                })}
          </li>
        ))}
      </ul>
      <p className="mt-1 text-xs text-neutral-600 dark:text-neutral-300">
        {t("settings.engine.colibri.sessionFailureHint")}
      </p>
    </div>
  );
}

function ColibriBody({ status }: { status: ColibriStatus }) {
  const t = useT();
  const [asking, setAsking] = useState(false);
  const [accepted, setAccepted] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const stateId = useId();

  // Action du pack en attente de la réponse du moteur (installer, activer
  // ou couper, retirer) : une seule à la fois. La référence arrête un second
  // clic arrivé avant le rendu qui désactive les boutons.
  const [working, setWorking] = useState(false);
  const inFlight = useRef(false);

  const report = async (action: () => Promise<void>) => {
    setActionError(null);
    try {
      await action();
    } catch (cause) {
      if (mounted.current) setActionError(errorMessage(cause));
    }
  };
  /** Action qui change le pack : refusée tant qu'une autre est en cours. */
  const run = async (action: () => Promise<void>) => {
    if (inFlight.current) return;
    inFlight.current = true;
    setWorking(true);
    await report(action);
    inFlight.current = false;
    if (mounted.current) setWorking(false);
  };

  const busy =
    status.phase === "downloading" ||
    status.phase === "verifying" ||
    status.phase === "removing";
  // Un arrêt demandé n'est pas une panne : dit sans alerte.
  const cancelled = status.error === "cancelled";

  /** Logiciel tiers, source, binaires non signés, et le lien du projet. */
  const thirdParty = (
    <>
      <p className={MUTED} data-testid="engine-colibri-third-party">
        {t("settings.engine.colibri.thirdParty")}
      </p>
      <button
        type="button"
        className={LINK}
        onClick={() => void report(() => openExternal(status.homepage))}
      >
        {t("settings.engine.colibri.project")}
      </button>
    </>
  );

  let body: React.ReactNode;
  if (busy) {
    body = (
      <ColibriProgress
        status={status}
        onCancel={() => void report(colibriCancel)}
      />
    );
  } else if (status.phase === "installed") {
    body = (
      <>
        <div className="mt-1 flex items-center justify-between gap-3">
          <span
            aria-hidden="true"
            className="text-sm/6 text-neutral-800 dark:text-neutral-200"
          >
            {t("settings.engine.colibri.use")}
          </span>
          <Switch
            checked={status.enabled}
            label={t("settings.engine.colibri.use")}
            describedBy={stateId}
            disabled={working}
            onChange={(enabled) => void run(() => colibriSetEnabled(enabled))}
          />
        </div>
        <p id={stateId} className={MUTED} data-testid="engine-colibri-state">
          {status.enabled
            ? t("settings.engine.colibri.active")
            : t("settings.engine.colibri.off")}{" "}
          {t("settings.engine.colibri.installed", {
            version: status.version,
            size: formatBytes(t, status.installedBytes ?? 0),
          })}
        </p>
        {thirdParty}
        <div className="mt-2">
          <button
            type="button"
            className={BUTTON}
            disabled={working}
            onClick={() => void run(colibriRemove)}
          >
            {t("settings.engine.colibri.remove")}
          </button>
        </div>
      </>
    );
  } else if (asking) {
    body = (
      <div data-testid="engine-colibri-consent">
        <p className={MUTED}>{t("settings.engine.colibri.consent")}</p>
        {thirdParty}
        <label className="mt-2 flex items-start gap-2 text-sm/6 text-neutral-800 dark:text-neutral-200">
          <input
            type="checkbox"
            className="mt-1.5 accent-[var(--color-accent-fg)]"
            checked={accepted}
            onChange={(event) => setAccepted(event.target.checked)}
          />
          {t("settings.engine.colibri.accept")}
        </label>
        <div className="mt-2 flex gap-2">
          <button
            type="button"
            className={BUTTON}
            disabled={!accepted || working}
            onClick={() =>
              void run(async () => {
                await colibriInstall(true);
                if (mounted.current) {
                  setAsking(false);
                  setAccepted(false);
                }
              })
            }
          >
            {t("settings.engine.colibri.confirm")}
          </button>
          <button
            type="button"
            className={BUTTON}
            onClick={() => {
              setAsking(false);
              setAccepted(false);
            }}
          >
            {t("settings.engine.colibri.back")}
          </button>
        </div>
      </div>
    );
  } else {
    body = (
      <>
        <p className={MUTED} data-testid="engine-colibri-offer">
          {status.stale
            ? t("settings.engine.colibri.stale")
            : t("settings.engine.colibri.offer", {
                size: formatBytes(t, status.downloadBytes),
              })}
        </p>
        <p className={MUTED} data-testid="engine-colibri-limits">
          {t("settings.engine.colibri.conversationOnly")}
        </p>
        {thirdParty}
        <div className="mt-2">
          <button
            type="button"
            data-testid="engine-colibri-download"
            className={BUTTON}
            disabled={working}
            onClick={() => setAsking(true)}
          >
            {t("settings.engine.colibri.download")}
          </button>
        </div>
      </>
    );
  }

  return (
    <div className="mt-1">
      {body}
      {status.error !== null && !busy && cancelled && (
        <p className={`mt-2 ${MUTED}`} data-testid="engine-colibri-cancelled">
          {colibriErrorText(t, status.error, status.errorDetail)}
        </p>
      )}
      {status.error !== null && !busy && !cancelled && (
        <div role="alert" className={`mt-2 ${ERROR}`}>
          <p>{colibriErrorText(t, status.error, status.errorDetail)}</p>
          {status.errorDetail !== null && status.error !== "missingLibrary" && (
            <p data-testid="engine-colibri-detail">
              {t("settings.engine.colibri.detail", {
                detail: status.errorDetail,
              })}
            </p>
          )}
        </div>
      )}
      {actionError && (
        <p role="alert" className={`mt-2 ${ERROR}`}>
          {t("settings.engine.colibri.actionError", { message: actionError })}
        </p>
      )}
    </div>
  );
}

/** Téléchargement (jauge), vérification ou retrait ; « Cancel » sauf au retrait. */
function ColibriProgress({
  status,
  onCancel,
}: {
  status: ColibriStatus;
  onCancel: () => void;
}) {
  const t = useT();
  const percentage =
    status.totalBytes > 0
      ? Math.min(100, (status.completedBytes / status.totalBytes) * 100)
      : 0;
  const text =
    status.phase === "downloading"
      ? t("settings.engine.colibri.downloading", {
          done: formatBytes(t, status.completedBytes),
          total: formatBytes(t, status.totalBytes),
          percent: formatPercent(t.lang, Math.floor(percentage)),
        })
      : status.phase === "removing"
        ? t("settings.engine.colibri.removing")
        : t("settings.engine.colibri.verifying");
  return (
    <div data-testid="engine-colibri-progress">
      <p className={MUTED}>{text}</p>
      {status.phase === "downloading" && (
        <div
          role="progressbar"
          aria-label={t("settings.engine.colibri.progress")}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.floor(percentage)}
          aria-valuetext={text}
          className="relative mt-1 h-1.5 max-w-xs overflow-hidden rounded-full bg-neutral-200 dark:bg-neutral-700"
        >
          <div
            className="absolute top-0 left-0 h-full rounded-full bg-accent"
            style={{ width: `${percentage}%` }}
          />
        </div>
      )}
      {status.phase !== "removing" && (
        <div className="mt-2">
          <button type="button" className={BUTTON} onClick={onCancel}>
            {t("settings.engine.colibri.cancel")}
          </button>
        </div>
      )}
    </div>
  );
}
