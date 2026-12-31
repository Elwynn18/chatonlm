// Avis sous « Loading model... » (propre à ChatonLM) : le modèle de la
// conversation (`model` : celui du flux en cours), en cours de chargement,
// est plus gros que la mémoire et lu sur un disque qui n'est pas
// un SSD NVMe (`slowDisk` du moteur). Monté seulement pendant un chargement
// (Chat.tsx le donne à MessageList, qui le place sous la ligne) : il part
// avec elle, une fois par chargement, et rien n'est gardé dans l'historique.

import { useSlowDiskLoad } from "@/hooks/useSlowRun";
import { useT } from "@/i18n";

export function SlowDiskNotice({ model }: { model: string | null }) {
  const t = useT();
  const slow = useSlowDiskLoad(model);
  if (!slow) return null;
  return (
    <p
      data-testid="loading-slow-disk"
      className="mt-1 ml-6 text-sm text-amber-700 dark:text-amber-400"
    >
      {t("chat.messages.loadingSlowDisk")}
    </p>
  );
}
