// État du pack Colibrì (propre à ChatonLM), pour tout ce qui en dépend hors
// de sa section des réglages : carte « Engine » de l'onglet Models
// (ModelEngines.tsx), ligne de la fiche du ModelHub (VersionPanel.tsx). Lu
// une fois, puis suivi par l'événement `engine-colibri` du moteur, même
// quand la section Colibrì (Colibri.tsx, qui a son propre écouteur) n'est
// pas montée : un pack installé, activé, coupé ou retiré ailleurs se voit
// aussitôt.

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { colibriStatusKey } from "@/lib/engine";
import { colibriStatus, listenColibriStatus } from "@/lib/ipc";

export function useColibriStatus() {
  const queryClient = useQueryClient();
  useEffect(() => {
    let active = true;
    let stop: (() => void) | null = null;
    listenColibriStatus((status) =>
      queryClient.setQueryData(colibriStatusKey, status),
    ).then(
      (unlisten) => {
        if (active) stop = unlisten;
        else unlisten();
      },
      (error: unknown) =>
        console.error("Failed to listen for the Colibrì pack:", error),
    );
    return () => {
      active = false;
      stop?.();
    };
  }, [queryClient]);
  return useQuery({ queryKey: colibriStatusKey, queryFn: colibriStatus });
}
