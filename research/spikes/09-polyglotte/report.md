# Spike 09 : dépôt polyglotte (Rust + TypeScript + Python)

> Rapport rendu en texte par l'agent du spike (l'écriture du fichier lui a été refusée) et versé ici par l'orchestrateur, sans modification de fond.

Machine : 4 cœurs, Linux 6.18. Outils : rustc/cargo 1.97.0 (clippy 0.1.97, rustfmt 1.9.0), Bun 1.4.4, Node 22.23.5, Python 3.13.18, oxlint 1.97.0, Biome 2.6.10, ruff 0.16.9, yamllint 1.38.0, napi 3.17.0 / napi-derive 3.8.0 / napi-build 2.7.0 / @napi-rs/cli 3.12.0, Turborepo 2.11.14, moon 2.6.9, proto 0.64.2.

## 1. Question posée
Le principe proposé tient-il : language = attribute du project, provider choisi par (intention, language), trois portées d'intention (fichier, project, dépôt), portée d'outil déclarée par l'adaptateur ? Et comment exprimer la dépendance `apps/web` (Bun) → binding napi → crate Rust, qu'aucun manifeste natif côté Node ne déclare ?

## 2. Ce qui a été fait
- `repo/` : `crates/core` (package `core-lib`, pour éviter le conflict avec le crate `core`), `crates/core-node` (napi-rs, cdylib + `package.json` dans le même dossier), `apps/web` (TS/Bun, importe le binding), `packages/ui` (TS), `tools/scripts/migrate.py`, README.md, ci.yml, Dockerfile, `.prototools`, `rust-toolchain.toml`, `.codebase/config.toml`. Versions exactes, défauts volontaires dans chaque language. **napi-rs se construct sans difficulté** ; `bun apps/web/src/main.ts` appelle le binding (`hello-world`). Pas de bascule wasm-pack.
- `cbp/` : orchestrateur minimal écrit à côté du noyau 07 (reprise adaptée de `run.rs`, `model.rs`, `render.rs` ; original intact). Commands : `lint`, `format --check`, `graph` (texte, `--json`, `--dot`), `build` (`--affected`, `--dry-run`), `adapters`, `--plan`, `--json`, `--sarif`, `--jobs N`.
- Découverte : `git ls-files`, manifests Cargo.toml, package.json, pyproject.toml. Project = dossier portant une ou plusieurs **facettes** (language + manifeste) ; `crates/core-node` a deux facettes (rust + typescript).
- Routage : `[defaults.<language>] <intention> = "<provider>"`, exception `[folders."<dossier>".<language>]` (la plus proche gagne) ; `--plan` explique chaque choix.
- Portée d'outil par adaptateur : `workspace` (clippy, rustfmt : un seul cargo, `--workspace` ou `-p a -p b`), `file` (oxlint, Biome, ruff, yamllint : une invocation pour tous les projects).
- Fusion : un seul Outcome, SARIF avec un `run` par outil (invocation, code de sortie, notifications d'échec) ; outil absent ou planté = `runs[].error`, code 4, sans masquer les autres résultats.
- Graphe : arêtes natives (chemins Cargo, dépendances npm par nom de package), arête inter-language **déduite** (package.json avec clé `napi` + Cargo.toml `cdylib` dans le même dossier) ou **déclarée** (`[[link]] from, to, kind`). Chaque arête porte sa source : manifest / inferred / declared.
- Non implémenté : `--fix`, portée project pour lint/format, portée dépôt. La portée project est exercée par `build` (une étape `bun run build` par project).

## 3. Matrice de capacités (`cb adapters`)
| Adaptateur | Intention | Languages | Portée d'outil | Liste de fichiers | Position | Règle | Fixable en sortie | SARIF natif |
|---|---|---|---|---|---|---|---|---|
| clippy | lint | rust | workspace | non (-p) | oui | oui | oui | non |
| rustfmt (cargo fmt) | format | rust | workspace | non (-p/--all) | ligne du hunk | non | non | non |
| oxlint | lint | ts/js | fichier | oui | oui | oui | non | oui (non utilisé) |
| biome-lint | lint | ts, json | fichier | oui | oui | oui | non | non |
| biome (format) | format | ts, json | fichier | oui | non (ligne 0) | oui | non | non |
| ruff | lint | python | fichier | oui | oui | oui | oui | oui (non utilisé) |
| ruff-format | format | python | fichier | oui | non utilisée | non | oui | oui |
| yamllint | lint | yaml | fichier | oui | oui | oui | non | non |
| markdown, Dockerfile | tous | - | aucun provider (signalé dans le résultat) | - | - | - | - | - |

## 4. Ce qui se normalise bien, ce qui perd de l'information
Bien : fichier, ligne, colonne, sévérité, message, règle pour clippy/oxlint/Biome lint/ruff/yamllint. Un rapport humain, un `--json`, un SARIF à un run par outil. Les fichiers sans provider sont listés (« no lint provider for: dockerfile 1, json 5, markdown 1… »), jamais ignorés en silence.

Perte ou déformation :
- Identifiants de règle non unifiés (`clippy::needless_return`, `eslint/no-unused-vars`, `lint/suspicious/noDebugger`, `F401`, `document-start`).
- Formateurs : la sortie réelle est « fichier non formaté » ; Biome ligne 0 et diff écarté ; ruff-format sans règle ; rustfmt = texte `Diff in <chemin absolu>:<ligne>:` à parser (pas de format machine stable connu : non vérifié). Les modifications proposées (SARIF `fixes`) sont perdues.
- Clippy : cargo rejoue les messages par cible (lib et test) : déduplication nécessaire ; les avertissements rustc (`unused_variables`) sortent sans préfixe `clippy::`.
- Portée workspace et sélection : `cb lint crates/core` lance `cargo clippy -p core-lib` mais cargo lint tout le crate ; findings filtrés sure les fichiers demandés.
- « Fixable » connu seulement pour clippy et ruff ; inconnu pour oxlint, Biome, yamllint.

## 5. Measures (médianes de 10 runs, caches chauds, binaire `cb` en debug ; samples/measure-warm.txt)
| | À la main, séquentiel | cb --jobs 1 | cb --jobs 4 |
|---|---|---|---|
| lint (5 outils) | 244 ms | 266 ms | 162 ms |
| format --check (3 outils) | 114 ms | 120 ms | 63 ms |

Par outil à la main : clippy 74, oxlint 42, biome lint 46, ruff 8, yamllint 72, rustfmt 59 ms. Surcoût de cb ≈ 22 ms (lint), 6 ms (format) ; en parallèle, plus rapide que la some. Dépôt de 24 fichiers : measure de la mécanique, pas d'une vraie charge.

Cold (1 seul run, non significatif) : après `cargo clean`, cb lint 10 026 ms contre clippy seul 8 291 ms (autres outils ~0,2 s) ; l'écart est dans le bruit d'une compilation unique.

**Cargo une seule fois** : un shim `cargo` dans le PATH a journalisé exactement `cargo clippy --all-targets --message-format=json --quiet --workspace` pour lint et `cargo fmt --check --all -- --color never` pour format, malgré deux crates.

**Build du binding** (debug, `napi build`) : froid après `cargo clean` 12,0 s ; incrémental après modification de crates/core 1,2 s ; sans changement 1,3 s ; tout premier build avec téléchargement des crates 30 s. Pas de build release.

## 6. Graphe et build
`cb graph` :

```
apps/web [typescript] -> crates/core-node [typescript]   [npm / manifest]
apps/web [typescript] -> packages/ui [typescript]        [npm / manifest]
crates/core-node [rust] -> crates/core [rust]            [cargo / manifest]
crates/core-node [typescript] -> crates/core-node [rust] [napi / inferred]
vagues : 0 core, ui, scripts | 1 core-node[rust] | 2 core-node[ts] | 3 web
```

Dans cette disposition, la chaîne Node→Rust = npm `workspace:*` (déclaré) + chemin Cargo (déclaré) + un seul saut implicite (package.json napi construct la crate du même dossier), **déductible** du bloc `napi` et de `cdylib`. Aucune déclaration n'est nécessaire. Si le binding est séparé de sa crate (`tools-trial/split`, `packages/native` + `crates/core-node`), le graphe natif est **faux** : web en vague 1 avec la crate, sans ordre. Un `[[link]] from="packages/native" to="crates/core-node" kind="napi"` rétablit core → core-node → native → web. Proposition : déduction par défaut (napi, à terme wasm-pack, maturin, uniffi) + `[[link]]` explicite en secours, arêtes marquées manifest | inferred | declared.

Preuve que l'ordre compte : `bun run build` de apps/web sans binding construct échoue (`Could not resolve: "@example/core-node"`).

`cb build --dry-run --affected crates/core/src/lib.rs` reconstruit core (cargo), core-node (napi build), web ; pas ui ni scripts. Une modification de packages/ui ne reconstruit que web. Étapes en vagues ; crates Rust d'un workspace fusionnées en un seul `cargo build -p …`.

Piège : une première version lançait `cargo build -p core-node` puis `napi build` : crate compilée deux fois (10,8 s de trop à froid, napi utilise ses propres options). Règle ajoutée : la facette Rust visée par une arête napi n'a pas d'étape propre (« construite par » la facette Node).

## 7. Turborepo et moon (essais réels dans tools-trial/ ; samples/turbo.json, moon-*.yml)
Les pages consultées (turborepo.dev « Understanding your repository », datée du 2026-12-08 ; moonrepo.dev « config/project » et « concepts/project », moon v2, sans date) ne disent rien de Rust/Cargo ni de l'inférence : seuls les essais font foi.

**Turborepo 2.11.14** : le graphe ne contient que les packages ayant un package.json (core-node, ui, web) ; `crates/core` n'existe pas pour lui. Le binding est un package JS dont build = `napi build`. **Invalidation fausse par défaut** : après modification de crates/core/src/lib.rs, `core-node:build` = « cache hit » (binding périmé). Avec `"inputs": ["$TURBO_DEFAULT$", "$TURBO_ROOT$/crates/core/**"]` sure `@example/core-node#build` : cache miss à chaque modification. Il faut lister à la main les dossiers Rust. `web:build` est toujours cache miss dans l'essai, cause non étudiée (non vérifié).

**moon 2.6.9** : avec `toolchains.yml` (`rust: {}`) et un moon.yml par project, `moon project-graph` **infère core-node → core** (chemin Cargo) sans rien déclarer. web → core-node et web → ui (npm) **non inférées** dans l'essai (toolchain JS non activé ; cause non vérifiée) ; `dependsOn: [core-node, ui]` suffit. `deps: ['^:build']` ordonne correctement core:build (cargo) → core-node:build (napi) → web:build ; un project `language: typescript` peut dépendre d'un project rust. **Invalidation** (nécessite un dépôt git, sinon le hash ne change pas) : après modification de crates/core, core:build se rejoue mais core-node:build et web:build restent « cached » (périmés). Avec `inputs: [..., "/crates/core/src/**/*"]` sure core-node:build, toute la chaîne se rejoue.

**Un provider de workflow peut-il exécuter le graphe ?** Oui comme exécuteur et cache, si Codebase lui génère la configuration complète (projects, dependsOn, deps, inputs étendus aux dépendances d'une autre langue). Aucun ne déduit seul le lien binding→crate. Codebase doit posséder le graphe inter-languages (modèle `Repo.edges` du prototype) et le projeter vers le provider, inputs compris.

## 8. Chaînes d'outils figées
`.prototools` : rust 1.97.0, node 22.23.5, bun 1.4.4, python 3.13.18 (+ rust-toolchain.toml). **proto 0.64.2** : `proto status` reconnaît les quatre outils et versions exactes ; `proto install bun` a installé Bun 1.4.4 en 3 s, `proto run bun -- --version` = 1.4.4. Rust, Node, Python non installés via proto (non vérifié). **mise** : non essayé, non vérifié.

Ce que Codebase doit en faire : lire le fichier (pas le réécrire), vérifier avant exécution que outil et version actifs correspondent, sinon échouer avec la commande d'installation ; déclarer pour chaque adaptateur l'outil dont il dépend (clippy → rust, oxlint → node/bun, ruff → python) pour signaler une chaîne incomplète. Le prototype ne contrôle pas encore les versions. rust-toolchain.toml et .prototools donnent deux sources pour la version Rust : Codebase doit signaler leur incohérence.

## 9. Surprises et pièges
1. Un dossier = project à plusieurs facettes (Cargo.toml + package.json) : « language du project » ne suffit pas.
2. Le fichier a son propre type (.json, .yaml, .toml, .md, Dockerfile, lockfiles), indépendant du language du project ; Biome format JSON et TS (a reformaté les manifests).
3. Cargo rejoue les diagnostics en double ; clippy mélange avertissements rustc et clippy.
4. ruff 0.16 sans configuration signale aussi I001, UP031, etc. (observé).
5. Sans git, moon ne hache pas les entrées.
6. Double compilation Rust si cargo puis napi.
7. cargo fmt n'a pas de sortie machine (texte parsé).
8. Les fichiers générés du binding (index.js, index.d.ts, *.node) doivent être dans .gitignore, sinon la découverte via git les prend pour du code à linter.
9. `crates/core` : package nommé `core-lib` pour éviter le conflict avec `core`.

## 10. Effort estimé pour un adaptateur de ce type (ordres de grandeur, pas des measures)
Adaptateur fichier (oxlint, Biome, ruff, yamllint) : 0,5 jour chacun avec le mapping de données du noyau 07 (ici ~30 lignes de parsing en dur). Adaptateur workspace (clippy, rustfmt) : 1 à 1,5 jour. Découverte facettes + graphe Cargo/npm/Python : ~1 jour (ici ~400 lignes) ; chaque écosystème de plus 0,5 à 1 jour, chaque lien inter-language (maturin, wasm-pack, uniffi) 0,5 jour. Projection vers moon ou Turborepo avec inputs étendus : 2 à 3 jours chacun, non prototypée.

## 11. Le principe tient-il ? Oui, avec quatre corrections
Tient : provider par (intention, type de fichier) avec défaut par language et exception par dossier (testé : packages/ui lint avec Biome, le reste avec oxlint) ; portée d'outil déclarée (cargo une fois, prouvé par shim) ; rapport unique, SARIF à un run par outil ; graphe inter-languages.

Casse ou affaiblit :
1. Le language est un attribute de la **facette**, pas du project ; et le provider d'un fichier se choisit sure le **type du fichier**, pas sure le language du project.
2. Portée d'intention (fichier / project / dépôt) et portée d'outil sont **deux axes** : lint est d'intention fichier mais clippy l'exécute à la portée workspace ; il faut filtrer les résultats quand l'outil dépasse la sélection.
3. Le build demande un graphe de facettes avec arêtes typées et sourcées, un ordre en vagues, un « affecté par » (fermeture inverse), et la notion de facette « construite par une autre ».
4. L'invalidation de cache est le vrai risque : ni Turborepo ni moon ne propagent un changement Rust vers le binding sans inputs explicites (binding périmé constaté dans les deux).

À ajouter au modèle : (a) facette sous project (language, manifeste, nom, build) ; (b) type de fichier comme clé de routage ; (c) `tool_scope` et `languages` dans la déclaration d'adaptateur ; (d) arête de graphe avec kind et source, et `[[link]]` en config ; (e) section « fichiers sans provider » dans tout résultat ; (f) échec d'outil par run sans masquer les autres ; (g) dépendance adaptateur → chaîne d'outils (.prototools).

## 12. Verdict
Réaliste sous conditions : le routage par (intention, type de fichier) avec portée d'outil déclarée et un graphe de facettes inter-languages que Codebase possède (déduit, `[[link]]` en secours) fonctionne pour ~22 ms d'orchestration, mais il faut remplacer « language du project » par « facette », traiter l'invalidation de cache d'un provider de workflow comme une responsabilité de Codebase, et ne pas compter sure Turborepo ni moon pour comprendre le lien Node→Rust.
