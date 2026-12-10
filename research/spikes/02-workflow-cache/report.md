# Spike 02 : workflow neutre, cache, providers Turborepo et moon

> Rapport rendu en texte par l'agent du spike (l'écriture du fichier lui a été refusée) et versé ici par l'orchestrateur, sans modification de fond.

Date : 2026-12-10. Machine : VM Linux 6.18, 4 vCPU Intel Xeon 2,3 GHz, 16 Go, partagée avec d'autres spikes qui tournaient en même temps (temps bruités). Versions : turbo 2.11.14, moon 2.6.9 (`@moonrepo/cli`), Bun 1.4.4, Node 22.23.5, `turborepo-remote-cache` (ducktors) 3.0.5. Tout est épinglé exactement dans `monorepo/package.json` et `remote/ducktors/package.json`.

Légende : **Fait** = observé ici (sorties dans `outputs/`). **Déduction** = tirée des faits. **Non vérifié** = lu dans une source, non exécuté.

## 1. Question posée
Le cache est-il une option de l'intention « workflow » ? Peut-on décrire un workflow une fois dans un modèle neutre de Codebase, puis le faire exécuter par Turborepo ou moon via des adaptateurs qui déclarent leurs capacités ? Que perd-on à la traduction ? Un client qui n'est pas l'outil peut-il partager le cache distant par le protocole ? Que reste-t-il de l'ancien dépôt pour faire « notre » provider ?

## 2. Ce qui a été fait
**Livrables** (dans `/home/user/codebase-spikes/02-workflow-cache/`) :
- `monorepo/` : 3 paquets Bun/TS (`lib-a`, `lib-b` dépend de `lib-a`, `app` dépend des deux). Tâches `build`, `test`, `lint`, `e2e` (conditionnelle), `integration` (matrice), `dev` (longue), `release-notes` (jamais en cache).
- `monorepo/workflow.toml` : le modèle neutre (65 lignes). Contient `[workspace]`, `[projects.*] deps`, et `[task.*]` avec `run`, `needs` (`^x` = même tâche chez mes dépendances), `inputs`, `outputs`, `env`, `cache`, `when = { env = "CI" }`, `matrix = { shard = ["1","2"] }`, `persistent`, `projects`. Chemins : relatif = dans le project, `//x` = depuis la racine.
- `monorepo/generators/{model,turbo,moon}.ts` : `model.ts` charge le TOML et l'expanse (matrice, projects, garde `when`). `turbo.ts` écrit `turbo.json` et les `scripts` des `package.json`. `moon.ts` écrit `.moon/workspace.yml` et un `moon.yml` par project.
- `monorepo/tools/{task,when}.ts` : corps synthétique des tâches (délai fixe dans `tools/delays.json` : 800 ms build, 500 test, 300 lint…) et garde `when`. Chaque exécution réelle s'ajoute à `.runlog/executions.log`, la vérité terrain de « qui a tourné », indépendante du rapport de l'outil.
- `measure.sh`, `experiments.sh` : measure (temps + exécutions réelles) et scénarios locaux rejouables.
- `remote/` : `client.ts` (client Bun du cache turbo), `moon-reader.ts` et `moon-writer.ts` (clients Bun du cache moon), `probe-server.ts` (mini serveur HTTP), `demo.sh`, `demo-moon.sh`, `ducktors/`.
- `outputs/` : `local-experiments.txt`, `remote-turbo-demo.txt`, `remote-moon-demo.txt`, `moon-probe.log`, `turbo-dry.json`, `turbo-summary.json`, `moon-runReport.json`, `moon-action-graph.json`, `moon-project-graph.json`, `moon-query-*.json`.
- `turbo-remote-cache-openapi.json` : copie de la spec OpenAPI du cache distant Turborepo (récupérée le 2026-12-10).

Reproduire : `cd monorepo && bun install && cd .. && ./experiments.sh`. Pour le distant : serveur ducktors (`TURBO_TOKEN=fake-local-token STORAGE_PROVIDER=local STORAGE_PATH=<dir> STORAGE_PATH_USE_TMP_FOLDER=false PORT=3939 NODE_ENV=production`) puis `remote/demo.sh` ; pour moon, `bun remote/probe-server.ts 9093 <log> <store>` puis `remote/demo-moon.sh`. Jeton, équipe et URL sont factices et locaux.

**Measures locales** (extraits de `outputs/local-experiments.txt`). Méthode : `npx turbo run build test lint` / `npx moon run :build :test :lint`, 9 tâches, temps mur, 3 répétitions ; « exécutions réelles » = lignes ajoutées au journal. `npx` ajoute le démarrage Node, non isolé.

| Scénario | turbo 2.11.14 | moon 2.6.9 |
| --- | --- | --- |
| Run complete à froid (3 measures) | 3,37 / 3,51 / 3,70 s, 9 exécutions | 3,73 / 3,65 / 3,79 s, 9 exécutions |
| Rerun, tout en cache (3 measures) | 0,64 / 0,50 / 0,67 s, 0 exécution | 0,72 / 0,87 / 0,82 s, 0 exécution |
| `--force` | 3,65 s, 9 exécutions | 3,83 s, 9 exécutions |
| `dist` supprimé puis rerun | 0,65 s, 0 exécution, sorties restaurées | 0,80 s, 0 exécution, sorties restaurées |
| Modification de `lib-a/src` | 7 exécutions (build/test de lib-a, lib-b, app + lint lib-a) | idem, 7 |
| Retour au contenu précédent | 0 exécution | 0 exécution |
| Modification de `app/src` seul | 3 exécutions | 3 exécutions |
| Fichier hors `inputs` | 0 exécution | 0 exécution |
| `--affected`, lib-a modifié non commité | 7 exécutions (propage aux dépendants, tests inclus) | 5 exécutions : lib-a ×3, `lib-b:build`, `app:build` ; ni `lib-b:test` ni `app:test` |
| Cible limitée à lib-a | 3 exécutions (`--filter=@synth/lib-a`) | 3 exécutions (`lib-a:build lib-a:test lib-a:lint`) |

Le premier run de moon de la session a pris 6,40 s (une seule measure, initialisation). Chemin critique théorique : environ 2,9 s (3 × 800 ms + 500 ms).

**Autres faits locaux** :
- Early cutoff absent des deux côtés : un commentaire modifié dans `lib-a/src/index.ts` a reconstruit `lib-b` et `app` (7 exécutions). La sortie de `bun build` n'a pas été comparée octet à octet (non vérifié, probablement identique).
- `when` : sans `CI`, la garde sort 0 et le résultat est mis en cache. Avec `CI=true`, la tâche s'exécute (`CI` est dans `env` côté turbo, entrée `$CI` côté moon). Rerun : hit. La tâche « sautée » est rapportée comme réussie dans les deux outils.
- Matrice : aucun des deux ne la connaît. Le générateur l'expanse en `integration-1`, `integration-2` (variable `MATRIX_SHARD`) plus un agrégat `integration` (commande `noop`).
- Tâche longue : `dev` démarre dans les deux et s'arrête à `timeout`, sans processus orphelin.
- Sortie machine. turbo : `--dry=json` (hash, statut HIT/MISS, dépendances, entrées), `--summarize` (fichier `.turbo/runs/<id>.json`, durées et exit code), `--graph` en DOT. moon : `moon run` n'a pas d'option JSON ; le rapport est le fichier `.moon/cache/runReport.json` ; `moon query tasks|projects|affected`, `action-graph --json` et `project-graph --json` donnent du JSON pour le graphe et l'affected, pas pour une exécution.

**Cache distant, turbo (Fait).** Source : page « Remote Caching » de turborepo.com, lue le 2026-12-10 (page non datée ; spec OpenAPI version 1.0.0, sans `last-modified`). Elle dit que tout serveur HTTP conforme à la spec est utilisable, publie l'OpenAPI et précise que toutes les versions de turbo sont compatibles avec les endpoints v8. Endpoints : `GET /artifacts/status`, `HEAD|GET|PUT /artifacts/{hash}`, `POST /artifacts`, `POST /artifacts/events` ; auth Bearer laissée à l'implémenteur.
- Serveur ducktors 3.0.5 (MIT), stockage local, jeton statique factice. Piège : `STORAGE_PATH_USE_TMP_FOLDER` vaut vrai par défaut, donc le stockage va dans le dossier temporaire.
- `turbo run … --api http://localhost:3939 --token fake-local-token --team team_x` : à froid 4,08 s, 9 exécutions, 9 artefacts écrits. Cache local effacé : **0,89 s, 9 hits distants, 0 exécution**.
- Jeton faux : 401 par artefact, avertissement `failed to contact remote cache`, le run continue en local (exit 0).
- Format d'un artefact : tar zstd, entrées relatives à la racine du dépôt (`packages/lib-b/dist/index.js`, `packages/lib-b/.turbo/turbo-build.log`), nommé par le hash de tâche.
- Client non turbo (`remote/client.ts`, Bun seul, `Bun.zstdDecompressSync` et `Bun.Archive`) : il liste et extrait un artefact écrit par turbo. Il écrit par `PUT` un artefact fabriqué sous le hash attendu pour `lib-a#build` : turbo répond `cache hit, replaying logs`, 0 exécution, et le fichier posé est celui du client.
- Limit (Déduction) : le hash est calculé par turbo. Il n'a été obtenu qu'en le demandant à turbo (`--dry=json`). Un autre runner ne peut ni produire de hits pour les tâches de turbo ni l'inverse : on partage le serveur et le format, pas les clés. La signature d'intégrité (`remoteCache.signature`, en-tête `x-artifact-tag`) est dans la doc, non vérifiée.

**Cache distant, moon.** Source : page « Remote caching » de moonrepo.dev, lue le 2026-12-10. Moon parle la Bazel Remote Execution API v2 (cache d'actions, CAS, SHA-256, gRPC) avec un serveur comme `bazel-remote`, et propose `api: http`. `bazel-remote` n'a pas pu être lancé : l'accès GitHub à ce dépôt n'est pas activé dans la session et `go install` a été refusé par le système de permissions ; non contourné. **Le gRPC n'est pas testé.** `remote/probe-server.ts` (HTTP, stockage disque) montre ce que `remote: { api: http, host: http://127.0.0.1:9093 }` envoie :
- Disposition Bazel : `GET|PUT /moon-outputs/ac/<hash de tâche>` et `/moon-outputs/cas/<sha256>`, plus `GET /status` (404, toléré). À froid, 9 tâches : 9 `PUT ac` + 18 `PUT cas`. Cache local effacé : 9 `GET ac` + 9 `GET cas`, tous 200, **0 exécution, 0,95 s** (contre 4,22 s à froid).
- Le résultat d'action est du JSON (`stdoutDigest`, `stderrDigest`, `outputFiles[{path, digest}]`, `executionMetadata`), pas du protobuf, en HTTP.
- `remote/moon-reader.ts` relit un résultat (fichier de sortie, stdout). `remote/moon-writer.ts` écrit un blob CAS et un résultat d'action sous le hash attendu pour `lib-a:build` : moon répond `1 completed (1 cached)`, 0 exécution, et pose le fichier du client.
- Même limit : la clé est le hash de tâche interne à moon.
- Incohérence : le schéma `workspace.json` servi par moonrepo.dev le 2026-12-10 liste `unstable_remote`, pas `remote`, alors que moon 2.6.9 accept `remote`. Non tranché.

**Ancien dépôt** (lecture seule, `/home/user/codebase`, lignes comptées avec `wc`) : `codebase-plan` 4 732 lignes de source et 3 772 de tests ; `codebase-run` 3 339 + 4 241 ; `codebase/src/run/` 7 538 ; `codebase-cache` 4 248 + 3 986 ; `codebase-remote` 1 018 + 925. Ces crates n'ont été ni compilés ni lancés : leur état n'est pas vérifié.
- DEC-0057 : workflow = graphe d'étapes (`id`, `needs` entre étapes, étape sans cible = barrière, états success/failure/timed_out/skipped/cancelled).
- DEC-0058 : `matrix` (axes project, platform, valeurs littérales, 256 instances max) ; `when` en CEL évalué à la planification, sans E/S.
- DEC-0059 : un run de workflow est rapporté comme checks.
- DEC-0060 : clé de tâche schéma 1, SHA-256 d'un encodage canonique ; tâche sans `inputs` non cachée.
- DEC-0061 : magasin local `$CODEBASE_HOME/cache`, blobs par contenu, vérification à la restoration, éviction LRU.
- DEC-0062/0063 : env strict ; ce qu'un hit saute.
- DEC-0064 remplacée ; DEC-0066 acceptée : cache local actif par défaut quand tests et corpus différentiel sont verts.
- DEC-0054 (hors plage, lue) : l'enregistrement local est un `ActionResult` REAPI, et `codebase-remote` est un client REAPI v2 gRPC.

## 3. Matrice de capacités
« Fait » = exécuté ici. « Schéma » = lu dans les schémas officiels (turborepo.com/schema.json, moonrepo.dev/schemas/*.json, 2026-12-10), non exécuté.

| Capacité | turbo 2.11.14 | moon 2.6.9 | Notes |
| --- | --- | --- | --- |
| Graphe, `needs`, `^needs` | oui (fait) | oui (fait) | turbo déduit les dépendances de projects de `package.json` ; moon exige `dependsOn` |
| Commande dans le fichier de config | non | oui | turbo n'exécute que des scripts de `package.json` |
| Cache local par contenu | oui (fait) | oui (fait) | restoration des sorties : oui des deux côtés |
| Early cutoff | non (fait) | non (fait) | le hash d'un dépendant inclut celui de la dépendance |
| Cache distant | oui, HTTP v8 (fait) | oui, REAPI gRPC ou HTTP (HTTP fait, gRPC non vérifié) | |
| Protocole distant public et spécifié | oui, OpenAPI (fait) | oui, Bazel REAPI v2 (source : doc moon) | |
| Client tiers lit/écrit le cache distant | oui (fait) | oui en HTTP (fait) | clés internes : on partage le serveur, pas les clés |
| Inputs fins | oui | oui (+ `$VAR`, project externe) | |
| Outputs déclarés | oui | oui | |
| Env dans le hash | oui (`env`, mode strict, schéma) | seulement via entrée `$VAR` (fait) | sans `$CI`, moon ne distinguait pas les deux cas |
| `when` | non | non | garde de commande émulée ; `runInCI` de moon (schéma) est une autre notion, non testée |
| Matrice | non | non | expansion par le générateur : oui (fait) |
| Affected depuis git | oui, propage (fait) | particle : pas de propagation aux tâches des dépendants (fait) | |
| Filtres | oui (`--filter`, `...`, `^...`, `[ref]`) | particle (cibles `project:tâche`, `--query` non testé) | |
| Tâches longues | oui (fait) | oui (fait) | piège moon plus bas |
| Sortie JSON d'une exécution | oui (`--summarize`, `--dry=json`) | particle (fichier `runReport.json`, pas de `--json` sure `run`) | |
| Sortie JSON du graphe | oui | oui | |
| Hooks avant/après tâche | non (schéma) | non (schéma) | aucune clé `before`/`after` ; on ajoute une tâche |
| Timeout, relance | non (schéma) | oui (`timeout`, `retryCount`, schéma) | non testé |

## 4. Ce qui se normalise bien, ce qui perd de l'information
**Se normalise bien** : tâches, `needs`, `^needs`, `inputs`, `outputs`, `env`, `cache`, `persistent`, restriction par projects, chemins relatifs ou racine. Les deux outils donnent les mêmes exécutions réelles sure tous les scénarios locaux (modif lib-a, app, hors entrées, retour au contenu précédent).

**Émulation avec perte** :
- `when` : garde devant la commande. La tâche reste dans le graphe, « réussit » et est cachée ; le rapport ne dit pas « sautée ». Le CEL de DEC-0058 (git, plateforme, affected, matrice) ne se traduit pas ; seul le cas variable d'environment est couvert. Alternative (Déduction) : évaluer `when` à la planification dans Codebase et ne générer que les tâches retenues, au prix d'un fichier généré par exécution.
- `matrix` : tâches distinctes plus un agrégat ; `integration-1` replace l'instance `integration[shard=1]`.
- `affected` : sémantiques différentes (turbo propage, moon non). Déduction : Codebase doit calculer l'affected (c'est ce que fait `codebase-plan`) et passer une liste de cibles explicite.
- Dépendances de projects : deux sources de vérité (`package.json` et modèle). Le générateur turbo échoue si elles divergent.
- Étapes et barrières (DEC-0057) : émulables par agrégats sans commande, non testé pour les gates.

**Perte côté résultat** : formes de rapport différentes (turbo : fichier de synthèse ; moon : `runReport.json` avec `operations`), aucun ne dit « sauté par condition » ni l'instance de matrice. Le résultat normalisé n'est pas un simple renommage de champs.

## 5. Surprises et pièges
1. `moon run --affected` ne propage pas : seules les tâches dont les entrées contiennent un fichier modifié sont retenues. Pour que `lib-b:build` et `app:build` soient affectés par lib-a, il faut déclarer les fichiers de lib-a comme entrées de project externe (`inputs: [{ project: lib-a, filter: [...] }]`), ce que fait le générateur. Leurs tests restent non retenus : 5 exécutions contre 7.
2. `--downstream deep` de moon tire une tâche persistent : `app:dev` a démarré et le run ne s'est jamais terminé (interrompu à 20 s ; un premier essai est resté bloqué plus de 2 minutes avant d'être tué). Sans les entrées de project, le même drapeau n'a ajouté que `lib-a:test`, sans explication trouvée : non élucidé.
3. turbo exige les commands dans `package.json` : l'adaptateur réécrit les `scripts` d'un fichier qui n'est pas à lui. Les variables de matrice s'écrivent en préfixe (`MATRIX_SHARD=1 …`), non portable hors shell POSIX.
4. `Bun.YAML.stringify` n'écrit pas de retour à la ligne final : l'ajout de `remote:` à `workspace.yml` a produit une erreur de parsing moon. Corrigé dans le générateur.
5. Les agrégats de matrice sont sans cache dans cette configuration : ils se ré-exécutent à chaque run (2 `noop`).
6. Un hash de tâche n'est pas calculable de l'extérieur. Les démonstrations « un client Bun écrit, l'outil lit » ne marchent que parce que le hash a été demandé à turbo et lu dans les requêtes de moon.
7. ducktors : stockage dans le dossier temporaire par défaut ; le serveur journalise URL et `teamId`.
8. Machine partagée : l'écart turbo/moon (environ 0,2 s) est du même ordre que la dispersion entre répétitions (0,2 à 0,3 s) ; non significatif.
9. `bazel-remote` non obtenu : le chemin standard de moon vers un cache REAPI n'est pas validé.

## 6. Effort estimé pour un adaptateur de ce type
Estimations (Déduction, non mesurées), fondées sure la taille du spike (413 lignes TypeScript au total, dont 93 de modèle et 111 de générateurs) et sure les crates de l'ancien dépôt.
- Adaptateur « générateur » par provider, en Rust avec tests dorés : 1 à 2 semaines pour le sous-ensemble ci-dessus, plus 1 semaine pour un rapport normalisé (lecture de `--summarize` / `runReport.json`, états sautés). Le coût principal est dans les écarts de sémantique (affected, conditions) à déclarer comme capacités et à tester.
- Déclaration de capacités lisible par machine (oui / non / particle + raison) : quelques jours, la matrice du §3 en est la matière.
- « Notre » provider : l'ancien dépôt a déjà planificateur (graphe, affected, matrice, `when`), ordonnanceur, clé de tâche, magasin local et client REAPI. Hypothèse : si ces crates sont réutilisables, l'effort est une intégration de l'ordre de 2 à 4 semaines (brancher plan + run + cache derrière le contrat d'intention, aligner `workflow.toml` sure DEC-0057/0058, plus riche que ce modèle), plus la revalidation de leurs tests. S'il faut réécrire (environ 12 000 lignes de source et autant de tests), cela se compte en mois. À trancher en compliant d'abord l'existent.
- Distant : un client du protocole turbo est petit (50 lignes ici). REAPI gRPC existe déjà (`codebase-remote`, 1 018 lignes). Partager un cache entre Codebase et moon passerait par un serveur REAPI commun, pas par les clés.

## 7. Verdict
**Réaliste sous conditions** : graphe, entrées, sorties, environment, persistence et cache local se traduisent vers turbo et moon avec des hits identiques, et le cache distant est atteignable par protocole depuis un client tiers (turbo vérifié sure ducktors, moon vérifié en HTTP sure un serveur de sondage, gRPC non testé), mais `when`, `matrix` et `affected` ne sont natifs dans aucun des deux : Codebase doit planifier lui-même et ne confier aux providers qu'un graphe résolu, en acceptant de partager un serveur de cache et non des clés ou des résultats entre runners différents.
