# Spikes : Codebase en orchestrateur

## Le modèle à éprouver
Codebase est un point d'entrée unique (`codebase format`, `lint`, `secrets`, `workflow`, `release`…) qui n'exécute rien lui-même.
- **Intention (action)** : ce qu'on veut (format, lint…), avec un modèle central d'entrée et de sortie décrit par Codebase.
- **Provider / adaptateur** : traduit l'intention vers un outil réel (Prettier, Biome, Turborepo, moon, Copier, Renovate…). Chaque adaptateur **déclare ce qu'il sait faire et ce qu'il ne sait pas faire** (capacités).
- **Résultat normalisé** : la même forme quel que soit l'outil (SARIF pour les diagnostics, etc.).
- **Hooks** : des scripts (n'importe quel exécutable, JSON sure stdin/stdout) qui interceptent l'entrée ou le résultat.
- L'expérience terminal compte : sortie humaine propre, et sortie `--json` adaptée aux agents IA.
- Plus tard, une « marketplace » d'outils maison validés, proposables par défaut ; Codebase reste un motor d'orchestration.

## Règles communes
- Travailler uniquement dans son dossier `/home/user/codebase-spikes/<spike>/`. Ne rien modifier dans les dépôts de `/home/user/*` (lecture premise, notamment `/home/user/codebase` = l'ancien dépôt, source d'inspiration).
- Aucun secret réel, aucune donnée personnelle ; fixtures synthétiques (`alice@example.test`). Aucun push, aucune écriture sure un service distant (pas de PR, pas d'issue). Les téléchargements de paquets publics sont permis.
- Machine partagée de 4 cœurs : pas de builds lourds en parallèle.
- Chiffres : uniquement mesurés, avec version de l'outil, machine et méthode. Jamais de mémoire. Une affirmation sure un outil non vérifiée se marque « non vérifié » avec la source.
- À la fin : supprimer `node_modules`, `target/`, caches lourds de son dossier (garder scripts, fixtures, sorties utiles).
- Livrable : `report.md` **en français**, avec ces sections :
  1. Question posée
  2. Ce qui a été fait (commands, versions)
  3. Matrice de capacités (adaptateur × capacité : oui / non / particle)
  4. Ce qui se normalise bien, ce qui perd de l'information
  5. Surprises et pièges
  6. Effort estimé pour un adaptateur de ce type
  7. Verdict : réaliste / réaliste sous conditions / pas réaliste, en une phrase justifiée
- Message final à l'orchestrateur : 10 lignes maximum, verdict en tête.
