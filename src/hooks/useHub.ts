// Requêtes du ModelHub (propre à ChatonLM). Le moteur garde les réponses de
// Hugging Face en cache disque : relire une liste ne coûte qu'un appel local.
// Les estimations de mémoire (pastilles) dépendent de la longueur de contexte
// réglée : elle fait partie des clés, pour que tout soit relu quand elle
// change (la machine est toujours celle de l'app).

import {
  keepPreviousData,
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useCallback } from "react";
import type { HubFilters } from "@/bindings/HubFilters";
import type { HubScope } from "@/bindings/HubScope";
import { modelsKey } from "@/hooks/useModels";
import { useSettings } from "@/hooks/useSettings";
import { modelEnginesKey } from "@/lib/engine";
import {
  hubBrowse,
  hubDeleteModel,
  hubHardware,
  hubHome,
  hubInstalled,
  hubReadme,
  hubRepo,
  hubSearch,
} from "@/lib/ipc";

/** Préfixe de toutes les requêtes du ModelHub. */
export const hubKey = ["hub"] as const;
/** Préfixe des modèles installés (relus à la fin d'un téléchargement). */
export const hubInstalledKey = ["hub", "installed"] as const;

/** Les listes restent fraîches une minute (le moteur a son propre cache). */
const LIST_STALE_MS = 60 * 1000;

/**
 * Ce dont dépendent les estimations : la longueur de contexte réglée ; null
 * tant que les réglages ne sont pas lus.
 */
function useMachine(): { context: number } | null {
  const { settings } = useSettings();
  if (!settings) return null;
  return { context: settings.contextLength };
}

/**
 * Réglage « Show uncensored models » : la rubrique « Uncensored » de
 * l'accueil et de sa liste complète en dépend.
 */
function useShowUncensored(): boolean {
  return useSettings().settings?.showUncensored ?? false;
}

/** Mémoire de la machine ; null : elle ne se lit pas. */
export function useHubHardware() {
  const machine = useMachine();
  return useQuery({
    queryKey: ["hub", "hardware", machine],
    queryFn: hubHardware,
    enabled: machine !== null,
    staleTime: LIST_STALE_MS,
  });
}

/** Accueil filtré ; les données précédentes restent affichées pendant un changement de filtre. */
export function useHubHome(filters: HubFilters, enabled = true) {
  const machine = useMachine();
  const uncensored = useShowUncensored();
  return useQuery({
    queryKey: ["hub", "home", machine, uncensored, filters],
    queryFn: () => hubHome(filters),
    enabled: enabled && machine !== null,
    staleTime: LIST_STALE_MS,
    placeholderData: keepPreviousData,
  });
}

/** Liste complète d'une rubrique ou d'une famille. */
export function useHubBrowse(scope: HubScope | null, filters: HubFilters) {
  const machine = useMachine();
  const uncensored = useShowUncensored();
  return useQuery({
    queryKey: ["hub", "browse", machine, uncensored, scope, filters],
    queryFn: () => hubBrowse(scope!, filters),
    enabled: scope !== null && machine !== null,
    staleTime: LIST_STALE_MS,
    placeholderData: keepPreviousData,
  });
}

/** Recherche sur Hugging Face, page par page (curseur opaque du moteur). */
export function useHubSearch(text: string, filters: HubFilters) {
  const machine = useMachine();
  return useInfiniteQuery({
    queryKey: ["hub", "search", machine, text, filters],
    queryFn: ({ pageParam }) => hubSearch({ text, filters, cursor: pageParam }),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.nextCursor ?? undefined,
    enabled: text !== "" && machine !== null,
    staleTime: LIST_STALE_MS,
    placeholderData: keepPreviousData,
  });
}

/** Fiche d'un dépôt. */
export function useHubRepo(id: string) {
  const machine = useMachine();
  return useQuery({
    queryKey: ["hub", "repo", machine, id],
    queryFn: () => hubRepo(id),
    enabled: machine !== null,
    staleTime: LIST_STALE_MS,
  });
}

/**
 * Précise la mémoire de la version choisie d'une fiche quand le moteur la
 * dit à préciser (`refinable` : version découpée d'une architecture dont un
 * tenseur est lu sur le disque à la demande) : la fiche est redemandée pour
 * cette version, et sa réponse (cette version précisée, et celles qui
 * l'étaient déjà) remplace la fiche affichée. Une fois par version : après
 * la réponse, la version n'est plus à préciser ; en cas d'échec, elle garde
 * son estimation prudente (pas de nouvel essai tant que la fiche vit).
 */
export function useHubVersionMemory(
  id: string,
  version: { label: string; refinable: boolean } | null,
) {
  const machine = useMachine();
  const queryClient = useQueryClient();
  const label = version?.label ?? null;
  useQuery({
    queryKey: ["hub", "repo", machine, id, "version", label],
    queryFn: async () => {
      const result = await hubRepo(id, label ?? undefined);
      if (result.repo) {
        queryClient.setQueryData(["hub", "repo", machine, id], result);
      }
      return result;
    },
    enabled: machine !== null && version?.refinable === true,
    staleTime: Infinity,
    retry: false,
  });
}

/** Préfixe des README d'un dépôt (toutes révisions). */
export function hubReadmeKey(id: string) {
  return ["hub", "readme", id] as const;
}

/**
 * README d'un dépôt à une révision ; attendu tant que `revision` est null.
 * Lu, il ne change plus à cette révision ; en échec (hors ligne, limite de
 * requêtes), il n'est pas gardé : relu à la prochaine ouverture de la fiche.
 */
export function useHubReadme(id: string, revision: string | null) {
  return useQuery({
    queryKey: [...hubReadmeKey(id), revision],
    queryFn: () => hubReadme(id, revision!),
    enabled: revision !== null,
    staleTime: (query) => (query.state.data?.problem ? 0 : Infinity),
  });
}

/** Modèles installés (onglet Installed, badges). */
export function useHubInstalled() {
  return useQuery({
    queryKey: hubInstalledKey,
    queryFn: hubInstalled,
  });
}

/**
 * Suppression d'un modèle ; installés, sélecteur et carte « Engine » des
 * réglages (moteur par modèle) relus ensuite.
 */
export function useDeleteModel() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: hubDeleteModel,
    onSuccess: () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: hubInstalledKey }),
        queryClient.invalidateQueries({ queryKey: modelsKey }),
        queryClient.invalidateQueries({ queryKey: modelEnginesKey }),
      ]),
  });
}

/**
 * « Use in chat » : le modèle devient le modèle choisi, puis une nouvelle
 * conversation s'ouvre. Rejette si le réglage n'a pas pu être enregistré.
 */
export function useUseInChat() {
  const { setSettings } = useSettings();
  const navigate = useNavigate();
  return useCallback(
    async (model: string) => {
      await setSettings({ selectedModel: model });
      await navigate({ to: "/c/$chatId", params: { chatId: "new" } });
    },
    [setSettings, navigate],
  );
}
