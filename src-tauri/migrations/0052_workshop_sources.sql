-- Atelier, sources d'un projet données à la création en plus des pièces
-- jointes en texte : liens (page à lire, ou vidéo à transcrire) et fichiers
-- audio ou vidéo joints (transcrits à la collecte). Ils partent avec le
-- projet.

CREATE TABLE workshop_links (
    project_id INTEGER NOT NULL REFERENCES workshop_projects (id) ON DELETE CASCADE,
    position   INTEGER NOT NULL,
    -- Adresse http(s) normalisée.
    url        TEXT    NOT NULL,
    -- Nature choisie à la création : page lue, ou vidéo transcrite.
    kind       TEXT    NOT NULL CHECK (kind IN ('page', 'media')),
    PRIMARY KEY (project_id, position)
);

CREATE TABLE workshop_media (
    project_id INTEGER NOT NULL REFERENCES workshop_projects (id) ON DELETE CASCADE,
    position   INTEGER NOT NULL,
    -- Nom du fichier (montré, et nom de la source).
    name       TEXT    NOT NULL,
    -- Chemin absolu du fichier, tel que remis par le sélecteur ou le dépôt
    -- (le fichier reste où il est : il n'est pas copié).
    path       TEXT    NOT NULL,
    PRIMARY KEY (project_id, position)
);
