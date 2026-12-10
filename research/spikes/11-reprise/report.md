# Spike 11 : reprise de l'ancien dépôt (`/home/user/codebase`)

## 1. Question posée

Qu'est-ce qui, dans l'ancien dépôt, est réellement réutilisable pour un Codebase recadré en orchestrateur d'intentions à providers interchangeables, et dans quel état ? Les spikes 01, 02, 03, 07 et 09 concluent tous « l'ancien dépôt a déjà X, réutilisable s'il compile » : ce spike vérifie le « s'il compile » et classe chaque crate.

## 2. Ce qui a été fait

- Toolchain : rustc et cargo 1.93.0 (`rust-toolchain.toml`), machine 4 cœurs partagée, `-j2`, `CARGO_TARGET_DIR=/home/user/codebase-spikes/11-reprise/target`. Dépôt lu à `8a1fce8` (2026-12-07). Le mode `--offline` a échoué (dépendances non en cache) : les dépendances ont été téléchargées de crates.io.
- `cargo build --workspace -j2` : 1 min 27 s, 0 avertissement.
- `cargo test --workspace -j2 --no-fail-fast` : 9 min 42 s murales. 2 569 passés, 2 échoués, 13 ignorés (sommes de `out/test-full.txt`, rattachées aux crates par `out/bin2pkg.json`).
- `cargo clippy -p <crate> -j2 -- -D warnings` pour les 23 membres : 0 erreur, 0 avertissement. En plus `cargo clippy --workspace --all-targets -j2 -- -D warnings` : 0 erreur (1 min 11 s).
- `cargo tree -e normal` (profondeur 1 et fermeture transitive), `wc -l`, `grep` pour la dette et le vocabulaire. Lecture des `lib.rs`, de `docs/capabilities.md`, `docs/hooks.md`, `docs/corpus.md` (en-têtes), et des rapports 01, 02, 03, 07, 09. Le rapport du spike 10 n'existe pas à la date du 2026-12-10.
- Tests réseau non lancés : les quatre `*_real` ne s'exécutent qu'avec `CODEBASE_NETWORK_TESTS=1` et sortent sinon en succès sans rien vérifier. Leur état n'est donc pas vérifié.
- Détail par crate : `inventory.md`. Sorties brutes : `out/`.

## 3. Matrice crate × compile / tests / clippy / verdict

| Crate | Source | Compile | Tests (passés / échoués / ignorés) | Clippy | Verdict |
|---|---:|---|---|---|---|
| diagnostic | 2 224 | oui | 65 / 0 / 0 | 0 | Tel quel (remplacer `Severity`, `Finding`) |
| junit | 284 | oui | 10 / 0 / 0 | 0 | Tel quel |
| github | 757 | oui | 27 / 0 / 0 | 0 | Tel quel (optionnel) |
| broker | 1 355 | oui | 38 / **1** / 0 | 0 | Tel quel + corriger un test instable |
| cache | 4 248 | oui | 107 / 0 / 0 | 0 | Tel quel |
| remote | 1 018 | oui | 18 / 0 / 1 | 0 | Tel quel (89 paquets externes) |
| observe | 1 243 | oui | 17 / 0 / 0 | 0 | Tel quel |
| run | 3 339 | oui | 92 / 0 / 0 | 0 | Tel quel |
| vcs | 1 791 | oui | 40 / 0 / 0 | 0 | Tel quel |
| plan | 4 732 | oui | 74 / 0 / 0 | 0 | En adaptant |
| fetch | 3 372 | oui | 80 / 0 / 2 | 0 | En adaptant |
| store | 3 410 | oui | 64 / 0 / 0 | 0 | En adaptant |
| tools | 3 167 | oui | 70 / 0 / 0 | 0 | En adaptant |
| template | 4 864 | oui | 87 / 0 / 0 | 0 | En adaptant |
| update | 4 399 | oui | 171 / 0 / 1 | 0 | En adaptant |
| ecosystems | 1 363 | oui | 28 / 0 / 4 | 0 | En adaptant |
| model | 1 009 | oui | 3 / 0 / 0 | 0 | En adaptant lourdement |
| report | 1 921 | oui | 63 / 0 / 0 | 0 | En adaptant |
| status | 610 | oui | 11 / 0 / 0 | 0 | S'en inspirer |
| contract | 7 115 | oui | 172 / 0 / 0 | 0 | S'en inspirer (5 utilitaires à extraire) |
| rules | 6 037 | oui | 130 / 0 / 2 | 0 | Abandonner CEL et règles, récupérer à la pièce |
| codebase (binaire) | 25 865 | oui | 1 068 / 0 / 3 | 0 | S'en inspirer, piller `run/`, `cache/`, `hooks.rs` |
| xtask | 3 223 | oui | 134 / **1** / 0 | 0 | S'en inspirer, garder le corpus différentiel |

Raisons d'une phrase, avec la classification demandée (noyau ; intention + adaptateurs ; provider maison workflow, cache, toolchain, template ; vocabulaire obsolète) :

- **diagnostic** (adaptateurs, résultat normalisé) : cinq parseurs (`sarif`, `cargo-json`, `regex-lines`, `json-path`, `unified-diff`), conversion d'unités de colonne et fixtures dorées d'outils réels ; c'est le modèle de résultat que les spikes 01 et 07 ont redécrit. Il ne dépend du reste que par `Severity` (7 usages) et `Finding` (2 usages).
- **report** (résultat normalisé) : rendu texte, JSON, SARIF 2.1.0 et commands de workflow GitHub, déterministe ; à rebrancher de `Finding` vers `Diagnostic` (3 usages de `Finding`, 3 de `Severity`).
- **junit, github** (adaptateurs, périphérie) : autonomes, sans dépendance interne ; utiles seulement si Codebase lit des rapports de tests ou annotate les contrôles GitHub.
- **vcs, ecosystems, model** (noyau, découverte) : lectures npm et Cargo, accès git par la ligne de commande, modèle de projects et d'arêtes. Le spike 09 a montré que le language est un attribute de la **facette** et non du project, et que le graphe a besoin d'arêtes typées et sourcées : `model` est à remodeler, `ecosystems` et `vcs` à garder.
- **plan, run, broker, observe, cache, remote** (provider workflow et cache maison) : planificateur (graphe, `--affected`, matrice, `when`), ordonnanceur sans processus ni horloge (testé avec un faux exécuteur), jetons de resources par fichier, observation des écritures, clé de tâche, enregistrement et magasin local, client REAPI. Le spike 02 l'avait supposé réutilisable sans l'avoir compilé : c'est compilé et testé (voir §5 pour les deux réserves). `plan` embarque le `when` en CEL (`rules::when`), à remplacer ou à garder isolé.
- **tools, fetch, store** (provider toolchain maison) : manifests d'outils en données, téléchargement avec contrôle du verrou et refus d'archives hostiles (2 466 lignes de tests), installation atomique par machine. Ne se reprend que si Codebase fournit lui-même la chaîne d'outils ; le spike 09 note la dépendance « adaptateur → chaîne d'outils (`.prototools`) », donc **décision préalable**.
- **template, update** (provider template maison) : MiniJinja déterministe, propriété par fichier, fusion à trois voies, migrations, handoff. Le spike 03 conclut que Copier est pilotable mais que l'ancien motor fournit « 5 à 10 fois plus vite » la sortie machine, l'abandon/reprise et la propriété par fichier. Vocabulaire « layers » à renommer (46 fichiers touchés).
- **contract** (vocabulaire obsolète) : le contrat `codebase.toml`, noyau de l'ancien modèle (kinds, extends de layers, règles, `requires_capabilities`). On ne le reprend pas ; on extrait `suggest.rs` (39 lignes, plus proche nom), `locate.rs` (165, position dans le TOML : le spike 07 relève que ses erreurs perdent ligne et colonne), `glob.rs` (105), `date.rs` (96), `merge.rs` (328). `capability.rs` (850) décrit déjà capacité et motor déclaratifs : source d'inspiration pour le format d'adaptateur.
- **rules** (vocabulaire obsolète : règles L1, CEL L2) : 6 037 lignes dont `expr.rs` 839 et `when.rs` 535 pour CEL. À abandonner comme motor ; à piller : `commit.rs` (265), `codeowners.rs` (164), `licence.rs` (234), `delegate.rs` (885, délégation d'outils), `versions.rs`.
- **status** : rapport d'état du dépôt par l'ancien modèle (14 fichiers mentionnent « layers ») ; s'en inspirer pour `codebase status --json`.
- **binaire codebase** : racine de composition. `run/` (7 538 lignes) et `cache/` (4 543) sont la colle du provider workflow, `hooks.rs` (1 548) installe des hooks **git** (pas des hooks d'interception JSON du nouveau modèle). Reste (13 784 lignes) : commands de l'ancien produit (`check`, `layers`, `update`, `doctor`, `scaffold`…).
- **xtask** : sorties de release, auto-test des lints, **corpus différentiel** (`xtask/src/corpus/`, 1 261 + 417 + 286 + 252 lignes, 15 dépôts publics épinglés) : c'est le garde-fou contre les faux succès de cache, que le spike 09 désigne comme « le vrai risque » (invalidation).

## 4. Ce qui se transporte bien, ce qui perd de l'information

Se transporte bien : tout ce qui est **pur** (octets en entrée, structure en sortie, ni fichier ni processus ni horloge) : `diagnostic`, `report`, `cache` (clé et enregistrement), `run` (machine à états), `junit`, `observe`, `ecosystems`, `template` et `update` (arbres en entrée). Ces crates n'importent presque rien du vocabulaire ancien.

Perd ou fausse : tout ce qui passe par `contract` et `model` (le tronc : 12 des 22 autres crates en dépendent, directement ou non). « layer » apparaît dans 2 201 lignes de 173 fichiers, « codebase.toml » dans 477 lignes. `Finding` (modèle ancien, sans fin de plage ni détail) est le résultat que `Diagnostic` a déjà dépassé. Le project monolingue (un language par project) ne tient pas face au constant du spike 09 (facette).

## 5. Surprises et pièges

1. **Tout compile, tout est propre.** 0 avertissement de build, 0 avertissement clippy (y compris `--all-targets` en `-D warnings`), 0 `unwrap`/`expect`/`panic`/indexation hors tests (interdits en `deny` dans le workspace, vérifié par clippy), 0 `unsafe` (forbid), 0 TODO. L'hypothèse commune des spikes tient sure l'état du code.
2. **Le `Cargo.lock` est cassé par une version retirée** : `serde`, `serde_core`, `serde_derive` 1.0.229 sont yanked (même constant que le spike 07). `cargo deny check` échoue (test `xtask --test j2`) ; 15 dépendants épinglent `=1.0.229`. Le build passe quand même grâce au lock. Un nouveau dépôt qui copie `Cargo.toml` hérite de l'échec ; correction : trois versions (le spike 07 a pris 1.0.230).
3. **Un test instable** : `codebase-broker --test slots`, `the_holder_file_tells_pid_task_and_time_and_is_ignored_when_its_lock_is_free` : 2 échecs sure 3 essais (cause non investiguée). À corriger avant de s'appuyer sure le courtier de resources.
4. **Les tests écrivent dans l'arbre de l'ancien dépôt** malgré `CARGO_TARGET_DIR` : `/home/user/codebase/target/` (1,7 Go) et `/home/user/codebase/.codebase/engines/rustfmt/…/rustfmt.toml`. Nettoyage refusé par les permissions ; à supprimer par l'orchestrateur (voir `inventory.md`). Tests non relancés.
5. **La taille « 71 000 lignes » est source plus tests** : 25 865 de source et 45 381 de tests. Un seul fichier de production dépasse 1 500 lignes (`hooks.rs`, 1 548) ; les six autres sont des fichiers de tests. La dette de taille est faible. Les décomptes « source » comprennent des modules de test en ligne (38 fichiers).
6. **Les tests `*_real` comptent comme passés sans rien tester** sans `CODEBASE_NETWORK_TESTS=1`. Les fixtures d'outils sont capturées sure Prettier 3.10.2, oxfmt 0.82.0, rustfmt 1.8.0, Biome 2.6.10, ESLint 10.16.0, Oxlint 1.96.0, clippy 0.1.93 : le spike 01 note qu'il faut les rejouer sure des versions plus récentes (non vérifié ici).
7. **Les « hooks » ne sont pas ceux du nouveau modèle** : ils sont limités aux événements git `pre-commit` et `commit-msg` (`docs/hooks.md`) ; pas d'interception d'entrée ou de résultat par exécutable JSON. À écrire.
8. **Poids des dépendances** : `remote` ajoute 89 paquets externes (tonic, tokio, prost) ; le binaire en tire 149. Le client REAPI mérite une feature ou une crate optionnelle.
9. **Durée des tests** : 9 min 42 s murales pour 2 569 tests sure 2 cœurs partagés ; le binaire `codebase` fait 268 s cumulées (1 068 tests d'intégration, la plupart lancent le binaire).

## 6. Effort estimé

Jugements, non mesurés, fondés sure les tailles ci-dessus et sure l'estimation du spike 02 (« 2 à 4 semaines d'intégration contre des mois de réécriture »).

- Tel quel : 9 crates, 16 259 lignes de source et 15 575 de tests. Copie, replacement de `Severity`/`Finding`, déplacement de `FileSource` et `glob_matches` : de l'ordre de 1 à 3 jours pour le groupe, plus la correction du test du courtier.
- En adaptant : 9 crates, 28 237 lignes de source et 22 322 de tests, plus `run/` et `cache/` du binaire (12 081 lignes). Renommer « layers », remplacer `contract`/`Workspace`, isoler CEL : de l'ordre de 1 à 3 semaines pour tout le groupe, par provider (workflow : 1 semaine ; template : 3 à 5 jours ; toolchain : 3 à 5 jours ; modèle et facettes : 1 semaine).
- Une réécriture du même périmètre (≈ 44 000 lignes de source avec ≈ 38 000 de tests, hypothèse) se compterait en mois ; la reprise épargne, grossièrement et sans measure, l'essentiel de l'effort sure ces blocs (fourchette de jugement : les deux tiers ou plus). Les blocs qui restent à écrire sont ceux du nouveau modèle : routeur d'intentions, déclaration de capacités des adaptateurs, hooks JSON, sortie `--json` pour agents.

## 7. Verdict

**Réaliste sous conditions** : le code est sain (compile, 2 569 tests dont 2 échecs identifiés, 0 avertissement clippy, 0 `unwrap` hors tests), donc la reprise des briques pures et des providers maison de workflow, cache, toolchain et template est crédible, à condition de laisser le contrat `codebase.toml`, le motor de règles CEL et le vocabulaire « layers » dans `codebase-old`, de corriger les trois pins `serde` yanked et le test instable du courtier, et de trancher avant de copier si Codebase fournit sa propre chaîne d'outils.

## Annexe : liste de reprise ordonnée

| # | Quoi copier dans le nouveau dépôt | Quand | Contre quel travail |
|---|---|---|---|
| 0 | Discipline : `[workspace.lints]` (unwrap, panic, indexation, allow en `deny`, `unsafe` forbid), `clippy.toml`, `deny.toml`, `rust-toolchain.toml` (1.93.0), `workspace.dependencies` épinglées | Jour 1 | Passer `serde` à une version non retirée (3 lignes) |
| 1 | `codebase-diagnostic` et ses fixtures (`crates/codebase-diagnostic/tests/fixtures/`, 20 fichiers) ; `codebase-report` | Premier adaptateur lint/format | Remplacer `Severity` et `Finding` par les types du noyau ; rejouer les fixtures avec les versions récentes des outils |
| 2 | `codebase-vcs`, `codebase-ecosystems`, `codebase-model` (remodelé en facettes) | Dès le noyau de découverte | Déplacer `FileSource`, `glob_matches` ; arêtes typées et sourcées (spike 09) |
| 3 | `codebase-contract` : `suggest.rs`, `locate.rs`, `glob.rs`, `date.rs`, `merge.rs` ; `capability.rs` comme inspiration du format d'adaptateur ; schémas `schema/*.json` comme modèles | Avec le format de configuration | Nouveau schéma ; ne pas copier `schema.rs`, `validate.rs`, `render.rs`, `workflow.rs` |
| 4 | Provider workflow maison : `codebase-plan`, `codebase-run`, `codebase-broker`, `codebase-observe`, `codebase-cache`, modules `run/` et `cache/` du binaire ; fixtures `tests/fixtures/{plan,cache,run}` ; corpus `xtask/src/corpus/` et `tests/corpus/` | Après le premier provider externe (moon ou Turborepo), car l'invalidation du cache est la responsabilité de Codebase (spike 09) | Isoler ou remplacer le `when` CEL ; corriger le test du courtier ; garder `remote` derrière une feature |
| 5 | Provider template maison : `codebase-template`, `codebase-update`, fixtures `merge`, `update`, `migrations`, `layers` | Seulement si le spike 03 est tranché contre Copier | Renommer « layers » ; sinon piloter Copier et garder `update/guide.rs`, `ownership.rs` comme inspiration |
| 6 | Provider toolchain maison : `codebase-tools`, `codebase-fetch`, `codebase-store`, `exec.rs`, `registry/tools/*.toml` | Après décision « chaîne d'outils maison ou `.prototools` » | Aligner sure le verrou et l'identité d'outil du nouveau modèle |
| 7 | À la pièce : `rules/{commit,codeowners,licence,delegate,versions}.rs`, `hooks.rs` (git), `status` | Quand l'intention correspondante arrive (`commits`, `hooks`, `status`) | Réécrire hors CEL et hors contrat ; les hooks JSON sont à créer |
| 8 | Ne pas copier : `contract` (hors §3), motor CEL (`rules/expr.rs`, `when.rs`), `tests/fixtures/rules`, `layers/`, le reste du binaire, `tests/expect` | | Garder `codebase-old` comme carrière en lecture |
