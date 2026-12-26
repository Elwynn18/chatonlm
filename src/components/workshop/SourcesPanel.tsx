// Sources d'un projet de l'Atelier (propre à ChatonLM) : ce que
// l'utilisateur a donné (pièces jointes, liens, fichiers audio ou vidéo) et
// les pages trouvées par la recherche, avec leur numéro (celui des renvois
// « [n] » du livrable), leur nature, leur nom, leur adresse (ouverte dans le
// navigateur par `ExternalLink`) et la taille du texte lu. Une source pas
// encore lue le dit ; une source en échec dit pourquoi, en clair (codes des
// outils du moteur traduits par la page, jamais montrés) ; sans modèle de
// dictée, un lien mène à la page où en installer un. Tenu à jour par
// `workshop_sources` (relu à chaque avis) et les événements `sourceReady` /
// `sourceFailed` du journal. Rien n'est montré pour un projet sans source.

import {
  DocumentTextIcon,
  FilmIcon,
  GlobeAltIcon,
} from "@heroicons/react/20/solid";
import { Link } from "@tanstack/react-router";
import { useId, useMemo } from "react";
import type { ProjectDetail } from "@/bindings/ProjectDetail";
import type { WorkshopEvent } from "@/bindings/WorkshopEvent";
import type { WorkshopSourceKind } from "@/bindings/WorkshopSourceKind";
import { ExternalLink } from "@/components/ExternalLink";
import { useWorkshopSources } from "@/components/workshop/queries";
import { useT } from "@/i18n";
import {
  isFinished,
  needsDictationModel,
  sourceFailureKey,
  type SourceRow,
  sourceRows,
} from "@/lib/workshop";

const LINK =
  "rounded font-medium text-accent-fg underline underline-offset-2 outline-none focus-visible:ring-2 focus-visible:ring-accent-fg";

export function SourcesPanel({
  detail,
  events,
}: {
  detail: ProjectDetail;
  events: readonly WorkshopEvent[];
}) {
  const t = useT();
  const headingId = useId();
  const listed = useWorkshopSources(detail.project.id);
  const rows = useMemo(
    () => sourceRows(detail, listed.data ?? [], events),
    [detail, listed.data, events],
  );
  if (rows.length === 0) return null;
  const finished = isFinished(detail.project.state);
  return (
    <section
      aria-labelledby={headingId}
      data-testid="workshop-sources"
      className="rounded-2xl border border-neutral-200 bg-white p-4 dark:border-neutral-700/70 dark:bg-neutral-800/60"
    >
      <h3
        id={headingId}
        className="mb-2 text-xs font-medium tracking-wide text-neutral-500 uppercase dark:text-neutral-400"
      >
        {t("workshop.sources.title")}
      </h3>
      <ol className="flex flex-col gap-2">
        {rows.map((row) => (
          <Source key={row.n} row={row} finished={finished} />
        ))}
      </ol>
    </section>
  );
}

/** Icône de la nature d'une source (décorative : la nature est dite). */
export function KindIcon({ kind }: { kind: WorkshopSourceKind }) {
  const className =
    "mt-0.5 h-4 w-4 flex-none text-neutral-500 dark:text-neutral-400";
  switch (kind) {
    case "file":
      return <DocumentTextIcon aria-hidden="true" className={className} />;
    case "page":
      return <GlobeAltIcon aria-hidden="true" className={className} />;
    case "media":
      return <FilmIcon aria-hidden="true" className={className} />;
  }
}

function Source({ row, finished }: { row: SourceRow; finished: boolean }) {
  const t = useT();
  return (
    <li
      data-testid="workshop-source"
      data-source={row.n}
      data-state={row.state}
      data-kind={row.kind}
      className="flex items-start gap-2 text-sm"
    >
      <span
        aria-label={t("workshop.sources.number", { number: row.n })}
        className="w-8 flex-none text-right text-neutral-600 tabular-nums dark:text-neutral-300"
      >
        {`[${row.n}]`}
      </span>
      <KindIcon kind={row.kind} />
      <span className="flex min-w-0 flex-col">
        {row.url ? (
          <ExternalLink
            href={row.url}
            className={`${LINK} break-words`}
            data-testid="workshop-source-link"
          >
            {row.name}
          </ExternalLink>
        ) : (
          <span className="break-words text-neutral-800 dark:text-neutral-100">
            {row.name}
          </span>
        )}
        <span className="text-xs text-neutral-500 dark:text-neutral-400">
          {t(`workshop.sources.kinds.${row.kind}`)}
          {" · "}
          {row.state === "ready" && row.chars !== null
            ? t("workshop.sources.chars", { count: row.chars })
            : row.state === "failed"
              ? t("workshop.sources.failed")
              : finished
                ? t("workshop.sources.notRead")
                : t("workshop.sources.pending")}
        </span>
        {row.code !== null && (
          <span
            data-testid="workshop-source-failure"
            data-code={row.code}
            className="text-sm text-red-600 dark:text-red-400"
          >
            {t(sourceFailureKey(row.code))}
            {needsDictationModel(row.code) && (
              <>
                {" "}
                <Link
                  to="/hub/transcription"
                  className={LINK}
                  data-testid="workshop-source-get-model"
                >
                  {t("workshop.sources.getDictationModel")}
                </Link>
              </>
            )}
          </span>
        )}
      </span>
    </li>
  );
}
