// Rapport de vérification d'un projet de l'Atelier (propre à ChatonLM), mis
// en forme et traduit par la page depuis `Report` : comment le livrable a
// été produit, sa longueur, les vérifications d'ensemble, ce qui reste « à
// revoir », les affirmations douteuses, les signalements, ce qui n'a PAS été
// vérifié, les sources (numéro, nature, nom, adresse ; citée ou non pour
// une analyse de documents ou une recherche ; donnée entière ou lue par
// notes, notes gardées, citations retirées des notes, repères qu'aucune note
// ne reprend ; sources données qui n'ont pu être ni lues ni transcrites,
// par leur nom), les passages entre guillemets retrouvés mot pour mot et les
// nombres absents des sources, les avertissements du projet, la relecture de
// la langue, puis les parties. Jamais de « vérifié » qui n'en est pas un : chaque point dit sa
// méthode. Boutons « Open the deliverable » et « Open the folder ».

import { DocumentTextIcon, FolderOpenIcon } from "@heroicons/react/20/solid";
import { type ReactNode, useId } from "react";
import type { Check } from "@/bindings/Check";
import type { Report } from "@/bindings/Report";
import type { WorkshopSourceReport } from "@/bindings/WorkshopSourceReport";
import { ExternalLink } from "@/components/ExternalLink";
import { BUTTON, PRIMARY_BUTTON } from "@/components/study/ui";
import { CheckRow } from "@/components/workshop/PartPanel";
import { KindIcon } from "@/components/workshop/SourcesPanel";
import { PartMark } from "@/components/workshop/ui";
import { useT } from "@/i18n";
import {
  isDoubtful,
  isSignal,
  isToReview,
  notCheckedKey,
  warningKey,
  wordsText,
} from "@/lib/workshop";

export function ReportView({
  report,
  criteria,
  onOpenFile,
  onOpenFolder,
}: {
  report: Report;
  /** Critères de la spécification (identifiant → texte). */
  criteria: ReadonlyMap<string, string>;
  onOpenFile: () => void;
  onOpenFolder: () => void;
}) {
  const t = useT();
  const headingId = useId();
  const all: Check[] = [
    ...report.checks,
    ...report.bricks.flatMap((brick) => brick.checks),
  ];
  const toReview = all.filter(isToReview);
  const doubtful = all.filter(isDoubtful);
  const signals = all.filter(isSignal);
  // Un même avertissement noté plusieurs fois n'est dit qu'une fois.
  const warnings = [
    ...new Set(report.warnings.map((code) => warningKey(code))),
  ];
  const notChecked = [...new Set(report.notChecked.map(notCheckedKey))];
  // « Citée » n'a de sens que là où le livrable doit s'appuyer sur ses
  // sources (ailleurs une pièce jointe sert d'exemple ou de matière).
  const cites =
    report.strategy === "research" || report.strategy === "documents";
  const showSources =
    report.sources.length > 0 ||
    report.quotesChecked > 0 ||
    report.figuresChecked > 0 ||
    report.readByNotes ||
    report.sourcesFailed.length > 0;
  return (
    <section
      aria-labelledby={headingId}
      data-testid="workshop-report"
      className="flex flex-col gap-4 rounded-2xl border border-neutral-200 bg-white p-5 dark:border-neutral-700/70 dark:bg-neutral-800/60"
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h3
            id={headingId}
            className="font-rounded text-lg font-medium text-neutral-900 dark:text-white"
          >
            {t("workshop.report.title")}
          </h3>
          <p className="text-sm text-neutral-600 dark:text-neutral-300">
            {t(`workshop.report.route.${report.route}`)}{" "}
            {report.targetWords !== null
              ? t("workshop.report.wordsTarget", {
                  words: wordsText(t, report.words),
                  target: wordsText(t, report.targetWords),
                })
              : t("workshop.report.words", {
                  words: wordsText(t, report.words),
                })}
          </p>
          <p
            data-testid="workshop-report-file"
            className="mt-1 font-mono text-xs break-all text-neutral-600 dark:text-neutral-300"
          >
            {t("workshop.report.file", { file: report.file })}
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <button
            type="button"
            className={PRIMARY_BUTTON}
            onClick={onOpenFile}
            data-testid="workshop-report-open-file"
          >
            <DocumentTextIcon aria-hidden="true" className="h-4 w-4" />
            {t("workshop.report.openFile")}
          </button>
          <button
            type="button"
            className={BUTTON}
            onClick={onOpenFolder}
            data-testid="workshop-report-open"
          >
            <FolderOpenIcon aria-hidden="true" className="h-4 w-4" />
            {t("workshop.report.openFolder")}
          </button>
        </div>
      </div>

      <Block
        title={t("workshop.report.criteria")}
        testId="workshop-report-checks"
      >
        {report.checks.length === 0 ? (
          // Rien de noté : ni « tout est tenu », ni le contraire.
          <p className="text-sm text-neutral-600 dark:text-neutral-300">
            {t("workshop.report.noChecks")}
          </p>
        ) : report.checks.every((check) => check.passed) ? (
          <p className="text-sm text-green-800 dark:text-green-400">
            {t("workshop.report.allGood")}
          </p>
        ) : null}
        {report.checks.length > 0 && (
          <ul className="flex flex-col gap-1.5">
            {report.checks.map((check, index) => (
              <CheckRow key={index} check={check} criteria={criteria} />
            ))}
          </ul>
        )}
        {report.judgedOnOutline && (
          <p className="text-sm text-neutral-600 dark:text-neutral-300">
            {t("workshop.report.outline")}
          </p>
        )}
      </Block>

      {(toReview.length > 0 || report.toReview > 0) && (
        <Block
          title={t("workshop.report.toReviewCount", {
            count: Math.max(report.toReview, toReview.length),
          })}
          testId="workshop-report-review"
        >
          <ul className="flex flex-col gap-1.5">
            {toReview.map((check, index) => (
              <CheckRow key={index} check={check} criteria={criteria} />
            ))}
          </ul>
        </Block>
      )}

      {(doubtful.length > 0 || report.doubtful > 0) && (
        <Block
          title={t("workshop.report.doubtfulCount", {
            count: Math.max(report.doubtful, doubtful.length),
          })}
          testId="workshop-report-doubtful"
        >
          <ul className="flex flex-col gap-1.5">
            {doubtful.map((check, index) => (
              <CheckRow key={index} check={check} criteria={criteria} />
            ))}
          </ul>
        </Block>
      )}

      {signals.length > 0 && (
        <Block
          title={t("workshop.report.signals")}
          testId="workshop-report-signals"
        >
          <ul className="flex flex-col gap-1.5">
            {signals.map((check, index) => (
              <CheckRow key={index} check={check} criteria={criteria} />
            ))}
          </ul>
        </Block>
      )}

      {showSources && (
        <Block
          title={t("workshop.report.sources")}
          testId="workshop-report-sources"
        >
          {report.readByNotes && (
            <p
              data-testid="workshop-report-by-notes"
              className="text-sm text-neutral-600 dark:text-neutral-300"
            >
              {t("workshop.report.readByNotes")}
            </p>
          )}
          {report.quotesChecked > 0 && (
            <p
              data-testid="workshop-report-quotes"
              className="text-sm text-neutral-700 dark:text-neutral-200"
            >
              {t("workshop.report.quotes", {
                checked: report.quotesChecked,
                found: report.quotesFound,
              })}
            </p>
          )}
          {report.figuresChecked > 0 && (
            <p
              data-testid="workshop-report-figures"
              className="text-sm text-neutral-700 dark:text-neutral-200"
            >
              {t("workshop.report.figures", {
                checked: report.figuresChecked,
                missing: report.figuresMissing,
              })}
            </p>
          )}
          {report.sources.length > 0 && (
            <ol className="flex flex-col gap-2">
              {report.sources.map((source) => (
                <SourceLine key={source.n} source={source} cites={cites} />
              ))}
            </ol>
          )}
          {report.sourcesFailed.length > 0 && (
            <div data-testid="workshop-report-sources-failed">
              <p className="text-sm text-neutral-700 dark:text-neutral-200">
                {t("workshop.report.sourcesFailed")}
              </p>
              <ul className="mt-1 flex flex-col gap-1 border-l-2 border-neutral-300 pl-3 dark:border-neutral-600">
                {report.sourcesFailed.map((name, index) => (
                  <li
                    key={index}
                    className="text-sm break-all text-neutral-800 dark:text-neutral-100"
                  >
                    {name}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </Block>
      )}

      {notChecked.length > 0 && (
        <Block
          title={t("workshop.report.notChecked")}
          testId="workshop-report-not-checked"
        >
          <ul className="flex flex-col gap-1 text-sm text-neutral-700 dark:text-neutral-200">
            {notChecked.map((key) => (
              <li key={key}>{t(key)}</li>
            ))}
          </ul>
        </Block>
      )}

      {warnings.length > 0 && (
        <Block
          title={t("workshop.report.warnings")}
          testId="workshop-report-warnings"
        >
          <ul className="flex flex-col gap-1 text-sm text-neutral-700 dark:text-neutral-200">
            {warnings.map((key) => (
              <li key={key}>{t(key)}</li>
            ))}
          </ul>
        </Block>
      )}

      {report.proofreadBlocks > 0 && (
        <p
          data-testid="workshop-report-proofread"
          className="text-sm text-neutral-600 dark:text-neutral-300"
        >
          {t("workshop.report.proofread", {
            blocks: report.proofreadBlocks,
            changed: report.proofreadChanged,
            rejected: report.proofreadRejected,
          })}
        </p>
      )}

      {report.bricks.length > 0 && (
        <Block
          title={t("workshop.report.parts")}
          testId="workshop-report-parts"
        >
          <ul className="flex flex-col gap-1">
            {report.bricks.map((brick) => (
              <li
                key={brick.id}
                data-testid="workshop-report-part"
                data-state={brick.state}
                className="flex items-center gap-2 text-sm"
              >
                <PartMark state={brick.state} />
                <span className="min-w-0 flex-1 truncate text-neutral-800 dark:text-neutral-100">
                  {brick.id === 0 ? t("workshop.plan.direct") : brick.title}
                </span>
                <span className="flex-none text-xs text-neutral-500 dark:text-neutral-400">
                  {t(`workshop.partStates.${brick.state}`)}
                  {brick.fixed && ` · ${t("workshop.report.fixed")}`}
                  {` · ${wordsText(t, brick.words)}`}
                </span>
              </li>
            ))}
          </ul>
        </Block>
      )}
    </section>
  );
}

/** Une source au rapport : ce qu'elle est, et ce que le projet en a fait. */
function SourceLine({
  source,
  cites,
}: {
  source: WorkshopSourceReport;
  cites: boolean;
}) {
  const t = useT();
  const facts = [
    t(`workshop.sources.kinds.${source.kind}`),
    ...(cites
      ? [
          source.cited
            ? t("workshop.report.cited")
            : t("workshop.report.notCited"),
        ]
      : []),
    ...(source.chunks === 0
      ? [t("workshop.report.sourceWhole")]
      : [
          t("workshop.report.sourcePassages", { count: source.chunks }),
          t("workshop.report.sourceNotes", { count: source.notes }),
        ]),
    ...(source.quotesDropped > 0
      ? [
          t("workshop.report.sourceQuotesDropped", {
            count: source.quotesDropped,
          }),
        ]
      : []),
    ...(source.landmarks > 0 && source.landmarksMissing > 0
      ? [
          t("workshop.report.sourceCoverage", {
            missing: source.landmarksMissing,
            total: source.landmarks,
          }),
        ]
      : []),
  ];
  return (
    <li
      data-testid="workshop-report-source"
      data-source={source.n}
      data-cited={source.cited}
      className="flex items-start gap-2 text-sm"
    >
      <span
        aria-label={t("workshop.sources.number", { number: source.n })}
        className="w-8 flex-none text-right text-neutral-600 tabular-nums dark:text-neutral-300"
      >
        {`[${source.n}]`}
      </span>
      <KindIcon kind={source.kind} />
      <span className="flex min-w-0 flex-col">
        {source.url ? (
          <ExternalLink
            href={source.url}
            className="rounded font-medium break-words text-accent-fg underline underline-offset-2 outline-none focus-visible:ring-2 focus-visible:ring-accent-fg"
          >
            {source.name}
          </ExternalLink>
        ) : (
          <span className="break-words text-neutral-800 dark:text-neutral-100">
            {source.name}
          </span>
        )}
        <span className="text-xs text-neutral-500 dark:text-neutral-400">
          {facts.join(" · ")}
        </span>
      </span>
    </li>
  );
}

function Block({
  title,
  testId,
  children,
}: {
  title: string;
  testId: string;
  children: ReactNode;
}) {
  return (
    <div data-testid={testId} className="flex flex-col gap-1.5">
      <h4 className="text-sm font-medium text-neutral-700 dark:text-neutral-300">
        {title}
      </h4>
      {children}
    </div>
  );
}
