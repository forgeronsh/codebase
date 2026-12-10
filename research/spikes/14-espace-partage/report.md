# Spike 14-espace-partage : un socle partagé entre worktrees

Rapport de l'agent du spike, enregistré par l'orchestrateur (l'écriture du fichier avait été refusée à l'agent). Mesures du 2026-12-10. Tout chiffre ci-dessous a été mesuré par l'agent (journaux dans `out/`, scripts dans `scripts/`). Ce qui n'a pas été exécuté est marqué « non vérifié ».

Machine : VM Linux 6.18, 4 vCPU, partagée. Un autre spike compilait en même temps : charge de 2,7 à 9 selon les moments, notée en `load` dans `out/*.tsv`. Système de fichiers : ext4. Versions : cargo et rustc 1.93.0 (`rust-toolchain.toml`), Bun 1.4.4, Node 22.23.5 (l'outil épinglé est 24.21.0, non installé), sccache 0.21.0 (`out/versions.txt`).

## 1. Question posée

Peut-on, de façon optionnelle et choisie par l'utilisateur, partager entre worktrees d'un même dépôt ce qui coûte du temps à chaque nouveau worktree : récupération des dépendances, compilation Rust, installation TypeScript ? Un worktree neuf doit être « chaud » vite et sans résultat faux. Quelle stratégie est correcte et gagnante, que doit posséder Codebase, que doit-il laisser aux outils ? L'estimation du propriétaire (un tiers d'une mission perdu en initialisation) est à vérifier, pas à reprendre.

## 2. Ce qui a été fait

Dépôts de test : clones dans `work/`, supprimés à la fin. Aucun dépôt de `/home/user` n'a été modifié. `CARGO_HOME`, `CARGO_TARGET_DIR`, le cache de Bun et celui de sccache sont restés dans le dossier du spike.

**Rust.** Dépôt `codebase` (HEAD `8a1fce8`, 254 paquets). Deux sous-ensembles, profil `dev`, `-j2` :

- S1 : `-p codebase-model -p codebase-cache` (41 unités au build, 2 de plus pour `test --no-run`). Sert à toutes les comparaisons.
- S2 : `-p codebase-run -p codebase-plan` (62 + 56 unités, cible de 2,6 Go, 1 195 fichiers). Sert à voir le passage à l'échelle.
- « Prêt à tester » = `git worktree add` + `cargo fetch --locked` + `cargo build` + `cargo test --no-run`. L'exécution de `cargo test` est mesurée à part.
- Les stratégies sont alternées, avec la charge notée à chaque phase.

**TypeScript.** Dépôt `linear` (HEAD `a640a95`, 586 paquets). Contrôle léger : `bun run lint` (oxlint), `bun run format:check` (oxfmt), `tsc` 7 incrémental sur `packages/contract` et `packages/db`, `vitest run packages/contract packages/db` (40 fichiers, 375 tests) par `bun --bun x vitest` (sous Node 22.23.5, Vitest 5.0.5 s'arrête). Pas de `bun run check` complet, pas de moon.

**sccache 0.21.0.** Version prise sur crates.io ; binaire musl de `github.com/mozilla/sccache/releases/download/v0.21.0/`, sha256 vérifié contre le `.sha256` du même hôte (intégrité seulement).

## 3. Matrice de capacités

Temps = « prêt à tester » sur S1, en secondes, charge de 3 à 4 sauf mention. Disque = par worktree supplémentaire.

| Stratégie | Temps à chaud | Disque | Justesse | Concurrence (3 agents) |
| --- | --- | --- | --- | --- |
| (a) `CARGO_TARGET_DIR` par worktree (référence) | 26,6 et 27,6 ; 21,7 pour le premier worktree | 570 Mo (S1) ; 2,6 Go (S2) | correcte | 48,4 s mur, 0 échec |
| (b) target partagé entre worktrees vivants | 13,9, ou 0 recompilation si les sources sont plus anciennes | 570 Mo en tout | **fausse** | 26,8 s mur ; les agents 2 et 3 ont testé le code de l'agent 1 |
| (c) sccache 0.21.0, disque local | 19,4 / 21,5 / 20,7, contre 24,6 / 27,7 sans (incrémental coupé des deux côtés) | cible 563 Mo + cache 186 Mo partagé | correcte par construction ; pas de test explicite de modification | non mesuré |
| (d) instantané du `target/` copié (`cp -a`) + mtime réglées | **2,0 et 2,5** (copie 0,25 s) ; **2,7** sur S2 (copie 1,8 s, contre 90,8 s à froid) | copie complète : 570 Mo (S1), 2 648 Mo (S2) | correcte avec le réglage décrit plus bas ; **fausse** avec la remise à zéro naïve | **14,4 s mur, 0 échec** |
| (d') même copie sans réglage des mtime | 15,2 | idem | correcte | non mesuré |
| (d'') copie par hardlinks (`cp -al`) | copie 0,01 s ; mêmes temps que (d) | 1 Mo pour 2,6 Go | **dégradée** : les deux cibles ne sont plus indépendantes | non mesuré |
| (d''') copie par reflink | **impossible** sur ext4 | sans objet | sans objet | sans objet |
| (e) `build.build-dir` séparé | coût d'une cible propre si propre au worktree ; 0 compilation s'il est partagé | intermédiaires 220 Mo, finals 30 Mo | partagé, reprend le défaut de (b) (déduit) | non mesuré |
| TS : store global de Bun | `bun install` à chaud 0,25 à 0,74 s ; `git worktree add` 5,6 à 6,5 s | ≈ 0 en plus | correcte | 0 échec |
| TS : copie de `node_modules` | `cp -a` 4,7 à 6,2 s ; `cp -al` 0,7 à 0,9 s | +1,1 Go ou ≈ 0 | correcte | non mesuré |
| TS : `git worktree add` creux (sans `docs/`) | 1,28 s au lieu de 5,6 à 6,5 s | ≈ 40 Mo au lieu de ≈ 700 Mo (estimé) | tests de `contract` et `db` verts ; `check` complet non lancé | 0 échec |

macOS : rien n'a été vérifié.

### Démonstration de l'interférence d'un target partagé (b)

Deux worktrees A et B, un seul `CARGO_TARGET_DIR`, un binaire qui affiche A ou B. B modifie son fichier et lance `cargo run` : « B ». A, non touché, lance `cargo run` : aucune recompilation, il affiche « B ». Cause : les unités des crates du dépôt ne dépendent pas du chemin absolu, et la fraîcheur ne repose que sur les mtime. En concurrence, l'agent 1 a compilé, les agents 2 et 3 zéro, et leur test sonde est passé vert sur le binaire de l'agent 1.

### Instantané : réglage des mtime et justesse

Instantané construit au commit `x` ; worktrees au commit `y` (un fichier change).

- Copie puis tous les fichiers suivis à une mtime de 2020 : faux, le test vert est celui du commit de l'instantané.
- Copie, mtime de 2020 pour tous, puis `touch` des seuls fichiers de `git diff --name-only x HEAD` : juste ; 2,0 et 2,5 s.
- Copie seule : juste ; 15,2 s.
- Piège : un worktree créé avant la fin du build de l'instantané est faussement à jour.
- `-Z checksum-freshness` existe dans cargo 1.93.0 (instable) ; non essayé.

### Option cargo `build.build-dir`

`CARGO_BUILD_BUILD_DIR` est accepté sur le canal stable sans `-Z`, et `-Z help` ne liste que `build-dir-new-layout` : l'option est donc stable dans 1.93.0, déduit et non lu dans la documentation. Gabarits acceptés : `{workspace-root}`, `{cargo-cache-home}`, `{workspace-path-hash}`.

### Concurrence

| Stratégie | Temps mur | Échecs | Disque des cibles |
| --- | --- | --- | --- |
| (d) instantané + mtime réglées | **14,4 s** | 0 ; chaque sonde passe sur son code | 1 750 Mo |
| (a) cible propre à froid | 48,4 s | 0 | 1 750 Mo |
| (b) cible partagée | 26,8 s | 0 apparent, **résultat faux** pour les agents 2 et 3 | 583 Mo |

TS, 3 agents : 46,1 s et 3,3 Go avec worktree complet, 50,5 s et 1,3 Go avec worktree creux, 0 échec ; charge de 7 à 9, écart non significatif.

## 4. Ce qui se normalise bien, ce qui perd de l'information

Se normalise bien : le résultat d'un worktree chaud, la clé d'un instantané Rust (version de rustc, `Cargo.lock`, profil, triplet, variables de compilation), la politique `off`, `instantané` ou `sccache` par écosystème, le réglage des mtime piloté par git.

Perd de l'information :

- La fraîcheur de cargo repose sur les mtime : l'instantané n'est correct que si Codebase connaît son commit et touche exactement ce qui diffère.
- Rien dans un `target/` ne dit pour quel commit il a été construit : il faut un manifeste.
- sccache ne couvre pas les proc-macros, les scripts de build et les binaires (32 appels non mis en cache sur 73).
- L'état incrémental de cargo n'est pas une sortie de tâche (DEC-0063) : l'instantané est un état de worktree, à part du cache de tâches.
- Clippy et `cargo check` : non mesurés, donc non couverts.

## 5. Surprises et pièges

1. Un target partagé n'est pas lent, il est faux.
2. La remise à zéro naïve des mtime est pire que pas de réglage.
3. Un worktree créé avant la fin du build de l'instantané est faussement à jour.
4. `cp --reflink=always` échoue sur ext4, et `bun install --backend=clonefile` retombe en silence sur des hardlinks.
5. `git worktree add` pèse près de 90 % de la préparation côté TS (`docs/` = 661 Mo suivis) ; un checkout creux le ramène à 1,28 s, au risque d'une tâche qui lit `docs/` (non lancée).
6. Copier `node_modules` n'apporte rien devant le store de Bun.
7. Le premier worktree coûte autant que les suivants : seul le registre est réutilisé via `CARGO_HOME`.
8. Écart aux consignes : jusqu'à 13 dossiers `target/` ont coexisté, disque libre jamais sous 6 Go.
9. La charge n'a pas pu être isolée : les écarts inférieurs à 10 à 15 % ne sont pas significatifs ; le facteur 10 de l'instantané et le gain de 20 à 30 % de sccache tiennent sur toutes les répétitions.

## 6. Effort estimé (jugement, non mesuré)

- Politique `[share]` dans `.codebase/`, manifeste d'instantané, worktree chaud : 1 à 2 semaines avec tests adverses.
- Éviction, `gc`, verrous d'écriture : environ 1 semaine.
- Copie par clonage de fichiers avec repli : 2 à 3 jours, plus une machine pour la vérifier.
- Checkout creux déclaré : 2 à 3 jours.
- Activation de sccache : 2 à 3 jours.

## 7. Verdict

**Réaliste sous conditions.** Un instantané du `target/` copié dans le nouveau worktree, avec les mtime réglées sur la différence git avec le commit de l'instantané, ramène un worktree Rust « prêt à tester » de 26,6 à 27,6 s à 2,0 à 2,5 s (S1) et de 90,8 s à 2,7 s (S2), sans erreur à trois agents simultanés. Le target partagé entre worktrees vivants est incorrect et doit être refusé. Conditions : un manifeste d'instantané, un réglage exact des mtime, un checkout creux pour TS, et une machine à système de fichiers à clonage pour vérifier la portabilité.

## 8. Anatomie mesurée

Le cycle mesuré (préparation puis tests) ne contient ni la réflexion d'un agent ni la durée d'une mission : la part « un tiers » n'est ni confirmée ni infirmée. Établi : sur un worktree frais, la préparation occupe 74 à 82 % du temps machine du cycle Rust, et 12 à 18 % avec un instantané. Côté TS, c'est l'arbre de travail qui pèse, pas l'installation : 28 % de « préparation + contrôle léger » en frais, 13 % avec un checkout creux.

| Rust S1 | Frais, s | Instantané, s |
| --- | --- | --- |
| `git worktree add` | 0,17 | 0,20 |
| copie de la cible | 0 | 0,24 |
| réglage des mtime | 0 | 0,02 |
| `cargo fetch` | 0,18 | 0,15 |
| `cargo build` | 22,41 | 0,80 |
| `cargo test --no-run` | 3,87 | 0,60 |
| **prêt à tester** | **26,63** | **2,01** |
| exécution des tests | 9,52 | 9,40 |

Sur S2, l'instantané passe de 90,82 s à 2,71 s, dont 1,79 s de copie (66 %) : la copie domine et croît avec la cible, c'est là que le clonage de fichiers changerait l'échelle.

### Rôle de Codebase

À posséder : `codebase install` seul chemin des outils (et de sccache s'il est activé) ; `codebase worktree new <branche>` (worktree, creux si la politique le dit, puis état chaud par écosystème) ; `codebase warm` (instantané depuis un worktree propre et vert, avec son manifeste) ; une politique optionnelle dans `.codebase/`, `off` par défaut ; l'éviction du magasin commun et `codebase gc` ; le refus par défaut du target partagé et des hardlinks, avec la raison.

À laisser aux outils : sccache (clés, éviction, serveur), le store de Bun, le registre de cargo et son verrou, la fraîcheur des compilations, les caches de tâches.

Non vérifié : macOS et Windows ; clippy et `cargo check` avec l'instantané ; un `bun run check` complet ; moon ; un cache vitest partagé ; sccache en concurrence.
