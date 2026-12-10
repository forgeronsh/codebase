# Spike 12 : empreintes des constants, base de référence et exclusions

> L'écriture du fichier a été refusée à l'agent du spike : il a rendu son rapport en texte, et l'orchestrateur l'a versé ici sans changement de fond. Tout se rejoue avec `./run-all.sh`.

**Date :** 2026-12-10.

**Machine :** Linux x86_64, 4 cœurs partagés. Charge de 2,6 à 3,1 pendant les measures de coût.

**Versions :**

- git 2.43.0, bun 1.4.4, Node 22.23.5, Go 1.24.7, cargo 1.97.0 (clippy 0.1.97).
- Outils TS, versions du spike 01 : ESLint 10.16.0 avec typescript-eslint 8.75.0, Biome 2.6.10, Oxlint 1.97.0, Prettier 3.10.2.
- TypeScript 5.9.3, dont l'API du compilateur sert à résoudre l'ancre.
- Secrets : gitleaks v8.30.1 et betterleaks v1.10.1, installés par `go install` puis supprimés.

## 1. Question posée

Codebase peut-il donner à chaque constant une empreinte qu'il calcule lui-même ? Elle doit rester stable quand on change d'outil et quand le code bouge. Deux usages :

- **(a) Une base de référence**, pour ne signaler que les nouveaux constants, y compris après un changement de fournisseur.
- **(b) Des exclusions portées par Codebase**, dans `.codebase/waivers.toml`, au lieu des commentaries propres à chaque outil.

Le texte emploie deux termes :

- **ancre** : l'élément du code auquel Codebase rattache un constant, quelle que soit la position donnée par l'outil ;
- **survivant** : un défaut toujours présent d'un commit au suivant.

## 2. Ce qui a été fait

### Fixtures

Elles sont générées par `scripts/make-fixture.ts`, `make-rust-fixture.ts` et `make-secrets-fixture.sh`.

**TypeScript** : un dépôt git de 9 commits (`work/repo`), avec 12 défauts au départ, identifiés de D1 à D14. Trois règles centrales sont en jeu : `no-unused-vars` (dont 2 imports), `eqeqeq` et `no-debugger`. Chaque commit joue un scénario :

| Commit | Scénario |
| --- | --- |
| 2 | Lignes et commentaire insérés au-dessus |
| 3 | Fichiers renommés |
| 4 | Deux functions permutées |
| 5 | Function déplacée vers un autre fichier |
| 6 | Un défaut corrigé, un nouveau défaut ajouté |
| 7 | Reformatage complete par Prettier : guillemets, points-virgules, tableau coupé sure 13 lignes |
| 8 | Function renommée |
| 9 | Ligne du défaut modifiée |

La fixture contient trois pièges volontaires :

- deux functions identiques dans un même fichier (D4 et D5) ;
- deux fichiers jumeaux (D13 et D14) ;
- une variable affectée sans être lue (D8).

La vérité terrain vient de marqueurs posés dans le générateur et recoupés par des motifs ; le script échoue s'ils divergent. Elle est écrite dans `work/truth/`, hors du dépôt.

**Rust** : 6 commits, clippy seul. Les défauts sont une variable inutilisée, deux `== true` identiques et un `dbg!`.

**Secrets** : 6 commits, avec des valeurs factices :

- un jeton GitHub, une clé AWS et un jeton Slack ;
- une copie dans un second fichier ;
- une rotation ;
- un reformatage.

**Commentaries hérités** : `fixtures/legacy` contient 11 directives `eslint-disable*`.

### Algorithms d'empreinte

Le code est dans `lib/fp.ts` (206 lignes) et `lib/match.ts` (20 lignes). La règle centrale vient de la table du spike 01 (`adapter/rules.ts`), avec un repli (voir 5.1). La normalisation « tok » retire les escapes, replace `'` par `"`, et retire `;` et `,`.

| Algorithm | Contenu de l'empreinte |
| --- | --- |
| `line-raw/v1` (témoin) | Règle, chemin, texte de la ligne donnée par l'outil |
| `line-text/v1` | Règle, chemin, texte sans escapes de la ligne d'ancre |
| `line-tok/v1` | Comme `line-text`, avec la normalisation tok |
| `context/v1` | Règle, chemin, 2 lignes non vides de part et d'autre, ligne du défaut comprise |
| `neighbors/v1` | Comme `context`, sans la ligne du défaut |
| `symbol-node/v1` | Règle, symbol englobant, texte tok du nœud de l'arbre syntaxique ; sans chemin |
| `symbol-node-path/v1` | Comme `symbol-node`, avec le chemin |

**L'ancre.** C'est un nœud que Codebase résout lui-même, sans tenir compte de la position donnée par l'outil :

- l'opérateur `==` ;
- l'instruction `debugger` ;
- la déclaration du nom, pour les variables et imports inutilisés.

En Rust, l'ancre est trouvée par des motifs textuels (le dernier `fn nom`, l'instruction jusqu'au `;`), sans analyseur.

**Défauts identiques.** Deux façons de les distinguer :

- **le rang** : la k-ième occurrence ;
- **le multiensemble** (suffixe `#ms`) : pas de rang, seul le nombre d'occurrences compte au rapprochement.

**Rapprochement.** Une cascade va du niveau le plus strict au plus lâche :

- un constant retrouvé au premier niveau est `unchanged` ;
- retrouvé à un niveau suivant, il est `updated` ;
- sinon il est `new`, ou `absent` s'il a disparu.

Deux cascades sont mesurées :

- **H** : `symbol-node-path`, puis `symbol-node`, puis `context`, puis `neighbors` ;
- **H-strict** : les deux premiers niveaux seulement.

### Prototype de CLI

`bin/cb.ts` (162 lignes) propose trois commands :

- `baseline` ;
- `check [--new-only] [--baseline] [--waivers] [--now]` ;
- `waive`.

Les fournisseurs sont ESLint, Biome et Oxlint, avec l'adaptateur du spike 01 copié. La sortie est en SARIF 2.1.0 :

- `ruleId` porte la règle centrale ;
- `partialFingerprints` porte 4 clés `codebase/<algo>/v1` ;
- `baselineState` et `run.baselineGuid` situent chaque constant par rapport à la base ;
- `suppressions` porte les exclusions ;
- les constants `absent` sont rejoués depuis la base.

50 fichiers SARIF (`out/sarif/`, `out/waivers/`) ont été validés contre `sarif-schema-2.1.0.json` avec jsonschema 4.26.0 : aucun n'est invalid.

### Ce que dit la spécification SARIF

Source : SARIF 2.1.0, OASIS Standard Errata 01 du 28 août 2023, HTML lu le 2026-12-10 (§3.27.16, §3.27.17, §3.27.23, §3.27.24 et annexe B).

- Le nom d'une clé de `partialFingerprints` est versionné et hiérarchique (`x/v1`). Le consommateur compare avec la plus haute version commune.
- Un producteur ne devrait pas y mettre ce qu'on peut déduire du fichier, ni un numéro de ligne absolu.
- L'empreinte n'a pas à être absolute stable.
- `baselineState` vaut `new`, `unchanged`, `updated` ou `absent`, par rapport au run désigné par `baselineGuid`. `updated` signifie « changé d'une façon que l'outil judge significative ».

GitHub code scanning n'utiliserait que la clé `primaryLocationLineHash`. Source : `/home/user/codebase/research/github-reporting-limits.md`, constant F6, relevé le 2026-12-03 par une autre session. **Non revérifié ici.**

## 3. Matrices

### 3.1 Fournisseurs × capacités liées aux empreintes (mesuré)

| Fournisseur | Empreinte native | Où | Dépend de la ligne | Identique à un autre outil | Directives honorées | Position du défaut |
| --- | --- | --- | --- | --- | --- | --- |
| ESLint 10.16.0 | Non. Clés JSON : column, endColumn, endLine, line, message, messageId, ruleId, severity, suggestions | | | | `eslint-disable` | L'affectation (D8) |
| Biome 2.6.10 | Oui | `--reporter=gitlab` seulement, entier décimal | Oui : 7 pertes sure 24 à l'insertion de lignes | 0/108 avec Oxlint | `biome-ignore` seulement | La déclaration (D8) ; pour un import, toute l'accolade |
| Oxlint 1.97.0 | Oui | `-f gitlab` seulement, 16 caractères hexadécimaux | Oui | 0/108 avec Biome | `oxlint-*` et `eslint-disable` (voir 5.9) | La déclaration (D8) |
| clippy 0.1.97 | Non | | | | `#[allow]` et `#[expect]` (non testé) | |
| gitleaks v8.30.1 | Oui | `chemin:règle:ligne` en mode dir, `sha:chemin:règle:ligne` en mode git | Oui, et dépend du chemin passé à l'outil | 15/21 avec betterleaks | `gitleaks:allow` | |
| betterleaks v1.10.1 | Oui | Idem | Idem | 15/21 | Idem | |

### 3.2 Algorithms × critères

Measures sure TypeScript, avec les 3 outils, par `scripts/eval.ts` (`out/eval.md`). Les défauts identiques sont distingués par le rang, sauf mention contraire.

- **Perdus** : des survivants dont l'empreinte ne se retrouve pas. Chacun compte à la fois comme un faux « nouveau » et un faux « corrigé ».
- **Échangés** : deux survivants dont les identités sont inversées, ce qui arrive parce que la fixture a des paires identiques. Le décompte reste juste, mais une exclusion posée sure l'un peut tomber sure l'autre.
- **Pas adjacents** : chaque commit comparé au suivant, soit 8 pas × 3 outils (285 survivants).
- **Depuis le commit 1** : le commit 1 comparé à chacun des 8 suivants, × 3 outils (276 survivants).
- **Natif** : Biome et Oxlint seulement (190 et 184 survivants).

| Algorithm | Changement d'outil (3 outils) | Pas adjacents : bien appariés (perdus + échangés) | Depuis le commit 1 | Collisions de clé de base | Coût |
| --- | --- | --- | --- | --- | --- |
| Natif Biome/Oxlint | 0 % (0/108) ; ESLint n'en a pas | 88,4 % (19+3) | 44,6 % (90+12) | 0 | Fourni |
| line-raw (témoin) | 91,7 % (99/108) : D8 | 83,2 % (42+6) | 48,9 % | 24 groupes / 27 états | ≈0 |
| line-text | 100 % (108/108) | 83,2 % (42+6) | 48,9 % (108+33) | 24/27 (D4/D5) | ≈0 |
| line-tok | 100 % | 91,6 % (18+6) | 65,2 % (63+33) | 24/27 | ≈0 |
| context | 100 % | 88,4 % (27+6) | 47,8 % (111+33) | 24/27 | ≈0 |
| neighbors | 100 % | 89,5 % (24+6) | 47,8 % (108+36) | 27/27 (D4/D5, D13/D14) | ≈0 |
| symbol-node | 100 % | 98,9 % (3+0, dont 6 jumeaux D13/D14 permutés) | 97,8 % (6+0, 42 permutations de jumeaux) | 27/27 (D13/D14) | Arbre syntaxique |
| symbol-node-path | 100 % | 94,7 % (15+0) | 79,3 % (57+0) | 0/27 | Arbre syntaxique |
| H, cascade de 4 niveaux, multiensemble | 100 % (324/324 paires) | 100 % (0+0) | 100 % (0+0) | Sans object | Arbre syntaxique |
| H-strict, 2 niveaux, multiensemble | 100 % | 98,9 % (3+0) | 97,8 % (6+0) | Sans object | Arbre syntaxique |
| H avec rang | 100 % | 98,9 % (3) | 90,2 % (27) | | Arbre syntaxique |

Détail par scénario : nombre de perdus ou échangés sure le nombre de survivants, pour les 3 outils (section 2c de `out/eval.md`).

| Pas | line-text | line-tok | context | symbol-node | symbol-node-path | Natif (2 outils) | H (multiensemble) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1→2 lignes insérées | 0/36 | 0/36 | 6/36 | 0/36 | 0/36 | 7/24 | 0/36 |
| 2→3 fichiers renommés | 9/36 | 9/36 | 9/36 | 6/36 (jumeaux) | 9/36 | 6/24 | 0/36 |
| 3→4 functions permutées | 6/36 | 6/36 | 9/36 | 0/36 | 0/36 | 7/24 | 0/36 |
| 4→5 function vers un autre fichier | 3/36 | 3/36 | 3/36 | 0/36 | 3/36 | 2/24 | 0/36 |
| 5→6 corrigé + nouveau | 0/33 | 0/33 | 0/33 | 0/33 | 0/33 | 0/22 | 0/33 |
| 6→7 reformatage complete | 27/36 | 3/36 | 3/36 | 0/36 | 0/36 | 0/24 | 0/36 |
| 7→8 function renommée | 0/36 | 0/36 | 0/36 | 3/36 | 3/36 | 0/24 | 0/36 |
| 8→9 ligne du défaut modifiée | 3/36 | 3/36 | 3/36 | 0/36 | 0/36 | 0/24 | 0/36 |

**Coût.** Médiane de 9 passes sure 324 constants en 27 lots : 74,4 ms au total, soit 0,23 ms par constant, analyse TypeScript et six algorithms compris. Minimum 44 ms, maximum 128 ms, charge 3,1.

- Le seul chargement du paquet `typescript` coûte environ 170 ms au démarrage du processus (3 measures, de 162 à 187 ms), contre 6 ms pour `bun -e 1`.
- Les linters sure le même commit, lecture du JSON comprise : ESLint 472 ms, Biome 49 ms, Oxlint 40 ms.
- Le coût d'une version Rust (tree-sitter ou oxc) n'a pas été mesuré.

### 3.3 Secrets

Mesuré par `scripts/secrets-fp.ts` (`out/secrets-eval.md`). L'empreinte est un sha256 de la valeur, tronqué à 16 caractères hexadécimaux et calculé en mémoire. La sortie JSON des outils n'est jamais écrite sure disque : seul le hash est conservé.

| Empreinte | gitleaks contre betterleaks (21 paires) | Conservée au movement du code (32 survivants, 2 outils) |
| --- | --- | --- |
| Native (`chemin:règle:ligne`) | 15/21 (71,4 %) | 20/32 |
| `secret-path/v1` (règle + hash + chemin) | 15/21 | 26/32 |
| `secret/v1` (règle + hash) | 15/21 | 30/32 |
| `value-path/v1` (hash + chemin) | 21/21 | 26/32 |
| `value/v1` (hash seul) | 21/21 | 30/32 |

- Les 6 écarts de règle viennent d'un seul secret : la clé AWS `AKIA…` est `aws-access-token` chez gitleaks et `generic-api-key` chez betterleaks.
- Les 2 « perdus » de `value/v1` sont deux copies du même jeton, aux identités inversées.
- **Base posée avec gitleaks au commit 1, contrôle par betterleaks.** `value/v1` rend exactement les nouveaux constants attendus aux 5 commits suivants : 0, 0, 1, 2, 2. La copie dans un second fichier et la rotation du jeton Slack comptent comme nouvelles. L'empreinte native en rend 3 ou 4 à chaque commit.
- **Mode historique**, gitleaks sure 6 commits : 9 constants, 9 empreintes natives, 4 empreintes `secret/v1`. Un secret donne une seule empreinte, quel que soit le nombre de commits.

### 3.4 Rust

Clippy seul, 6 commits (`out/rust-eval.md`). Perdus sure survivants, cumulés sure les 5 pas :

| line-text | context | symbol-node | symbol-node-path |
| --- | --- | --- | --- |
| 6/20 | 9/20 | 2/20 | 6/20 |

Le reformatage par rustfmt n'a rien fait perdre, mais les lignes étaient déjà conformes : peu probant. L'ancre Rust est un motif textuel.

## 4. Ce qui se normalise bien, ce qui perd de l'information

### Base de référence

Démonstration par `scripts/demo-baseline.ts` (`out/baseline-demo.md`). La base est posée avec Biome au commit 1 (12 empreintes). `check` tourne ensuite aux 8 commits suivants avec Biome, ESLint et Oxlint : 24 contrôles, dont 16 après changement de fournisseur. Cascade H, multiensemble.

- 12 nouveaux attendus, 12 rendus : aucun faux nouveau, aucun manqué.
- Le défaut corrigé (D7) est rendu `absent` aux 12 contrôles des commits 6 à 9, comme attendu.
- `check --new-only` au commit 9 rend un seul résultat (`eqeqeq`, `baselineState: new`), avec les mêmes `partialFingerprints` chez Biome et chez Oxlint (`out/sarif/new-only-09-*.sarif`).

**Réserve forte : un défaut neuf peut être masqué.** Le cas adverse est dans `scripts/adversarial.sh` : un défaut corrigé à un endroit est recopié dans une autre function. On attend 1 nouveau et 1 absent.

- Avec la cascade complète, le défaut est rendu `updated`, avec 0 nouveau et un code de sortie 0 : le défaut neuf est masqué.
- Avec les niveaux stricts seulement, on obtient bien 1 nouveau et 1 absent.

Sure la fixture, H-strict perd 3 survivants en pas adjacents et 6 depuis le commit 1 ; H n'en perd aucun. Mais cette précision de H vient du niveau `neighbors`, ajouté après avoir vu l'échec de D4 : c'est un biais d'adjustment.

### Exclusions

Démonstration par `scripts/demo-waivers.ts` (`out/waivers-demo.md`). `waivers.toml` est écrit au commit 1 avec Biome. Il contient 6 exclusions (D4, D6, D3, D10, D13, D8), avec les champs `id`, `rule`, `path`, `fingerprint`, `fallback`, `reason`, `owner` et `expires`. Il est appliqué aux 8 commits suivants, avec les 3 fournisseurs.

- 117 exclusions appliquées sure 144 attendues (81,3 %), aucune appliquée à tort.
- Elles survivent :
  - au changement d'outil ;
  - à l'insertion de lignes ;
  - à la permutation et au déplacement de function entre fichiers ;
  - au renommage de fichier, signalé par l'information `waiver-path` ;
  - au reformatage.
- Elles se perdent dans deux cas :
  - D4 après le renommage de sa function : 6 contrôles, `waiver-stale` ;
  - D13 après le renommage de son fichier : 21 contrôles, `waiver-ambiguous`. Il y a deux candidates identiques, donc rien n'est appliqué.

**Règle apprise en mesurant.** Un premier essai rapprochait de façon lâche, par le contexte. Il appliquait 27 exclusions au mauvais défaut : le jumeau D14 à la place de D13, D5 à la place de D4. Désormais :

- les exclusions n'utilisent que les niveaux stricts ;
- un niveau qui désigne plusieurs constants n'applique rien. C'est un échec fermé : le défaut reparaît, et un humain renouvelle l'exclusion.

**Expiration.**

- Avec `--now 2026-12-25`, `W-0006`, expirée le 2026-12-20, donne `error waiver-expired … alice@example.test en répond`. Le constant reparaît et le code de sortie vaut 1.
- Avec `--now 2027-03-02`, les 6 exclusions ont expiré.
- Une exclusion sans effect donne `info waiver-unused`.

### Migration de `eslint-disable` vers `biome-ignore`

Faite par `scripts/migrate-suppressions.ts` (`out/migration.txt`) sure les 11 directives héritées.

- ESLint rend 2 constants avec les commentaries et 13 sans : les directives suppriment 11 constants.
- Biome ignore `eslint-disable` et rend 13 constants.
- Oxlint lit `eslint-disable`, mais rend 1 constant (voir 5.9).

La migration passe par les empreintes : un constant supprimé chez ESLint a la même empreinte chez Biome, ce qui donne sa règle native Biome, donc le `biome-ignore` à écrire.

- 8 directives migrées à l'identique.
- 1 migrée en partie : un `eslint-disable-next-line` sans règle, traduit par « les règles qui se déclenchent aujourd'hui ».
- 2 directives inertes, supprimées :
  - l'une vise une règle absente de la config ;
  - l'autre vise le nom ESLint de base `no-unused-vars`, qui ne supprime pas la règle `@typescript-eslint/…` active.
- Après migration, Biome rend exactement les 2 constants d'ESLint, avec le même ensemble d'empreintes. Toutes les directives qui suppriment réellement quelque chose (9/9) sont reprises, et les 11 sont traitées.

Réserves :

1. Biome exige une raison. Quand l'original n'en a pas, la migration écrit un texte synthétique : `migrated from eslint-disable (…)`. Sinon, elle reprend la description qui suit `--`.
2. Biome n'a pas de forme « même ligne » : `eslint-disable-line` devient un commentaire sure la ligne précédente.
3. Un bloc devient `biome-ignore-start` et `biome-ignore-end`, avec `: raison` aussi sure la fin. Sans cela (premier essai), Biome ne signale que `suppressions/parse` et la plage reste ouverte jusqu'à la fin du fichier, ce qui masque un défaut non supprimé.
4. Deux règles sure une ligne donnent un `biome-ignore` par règle, empilés ; Biome l'accept (vérifié).
5. Une règle centrale peut correspondre à plusieurs règles Biome (`noUnusedVariables` ou `noUnusedImports`). La cible se lit donc sure le constant Biome de même empreinte, pas sure la seule table de règles.

**Autre voie : des exclusions Codebase.** `scripts/legacy-waivers.ts` crée une exclusion par constant supprimé (11), avec le propriétaire `to-review` et une expiration à 90 jours. Le résultat est le même avec ESLint, Biome et Oxlint : 11 constants exclus, 2 restants. Les contreparties :

- le propriétaire et l'expiration sont inventés, et demandent une validation humaine (DEC-0017) ;
- la portée de bloc n'est pas reprise : seuls les constants présents aujourd'hui sont exclus ;
- les diagnostics sans règle centrale, ici « Unused eslint-enable directive », ne peuvent pas être exclus. Le prototype les signale `unfingerprintable`.

**Conclusion.** La migration mécanique est faisable à 100 % sure ce corpus. Elle n'est sûre que guidée par un diff des constants avant et après ; la table de règles seule ne suffit pas.

### Ce qui se perd

- **Les diagnostics sans règle centrale ou sans résolveur d'ancre** n'ont pas d'empreinte, donc ni base ni exclusion. Le premier prototype plantait sure eux ; il avertit désormais.
- **Le symbol et la ligne du défaut modifiés ensemble** (commits 8 puis 9 cumulés) : aucun niveau strict ne reconnaît le défaut. Seul `neighbors` le retrouve, avec le risque décrit plus haut.
- **Le message de l'outil, sa sévérité native et ses correctifs** restent hors de l'empreinte, par conception, car ils diffèrent d'un outil à l'autre. Ils sont conservés dans `properties`.

## 5. Surprises et pièges

1. **Il faut une classe d'équivalence de règles en plus de la table du spike 01.** Pour les imports inutilisés, ESLint et Oxlint signalent `no-unused-vars`, Biome `no-unused-imports`. Sans repli, la stabilité entre outils tombe de 100 % à 83,3 % (90/108) pour tous les algorithms (`out/eval-nofold.md`). La table de règles doit porter un champ « classe d'empreinte ».
2. **Les positions du spike 01 ne suffisent pas.** Sans résolution d'ancre, le témoin `line-raw` plafonne à 91,7 %, à cause de D8 : ESLint désigne l'affectation, Biome et Oxlint la déclaration. L'ancre demande un analyseur par language et par famille de règles : c'est le vrai coût.
3. **C'est le reformatage qui fait le plus de dégâts.** `line-text` perd 27 survivants sure 36, `line-tok` 3, les algorithms à nœud ou à symbol aucun. La normalisation tok est une heuristique propre à JS et TS.
4. **Une fenêtre qui contient la ligne du défaut** perd le constant quand on insère une ligne voisine (6/36), quand on déplace le code ou quand on modifie la ligne. Sans la ligne du défaut, elle confond les functions copiées. DEC-0086 (« hash des lignes environnantes normalisées ») correspond à `context/v1` : 47,8 % depuis le commit 1, contre 97,8 % pour symbol + nœud.
5. **Le rang rend l'empreinte dépendante de l'ordre.** La permutation de D4 et D5, et le renommage d'un fichier jumeau, échangent les identités. En multiensemble, le décompte est juste mais l'identité reste ambiguë. Pour une exclusion, « ambigu » doit vouloir dire « ne s'applique pas ».
6. **Un niveau lâche masque des défauts neufs** (cas adverse). Une base utilisée comme barrière (`--new-only` en CI) ne doit employer que les niveaux stricts ; les niveaux lâches servent seulement à suggérer « déplacé ? ». Le compromis est à trancher : un faux nouveau, c'est du bruit ; un défaut masqué, c'est un risque.
7. **Les empreintes natives sont inutilisables pour ce besoin.** ESLint n'en a pas ; Biome et Oxlint n'en donnent que dans leur format `gitlab`. Elles contiennent la ligne (7 sure 24 perdues à l'insertion) et ne se recoupent jamais d'un outil à l'autre (0/108).
8. **L'empreinte native de gitleaks dépend du chemin passé.** `dir .` donne `src/config.py:aws-access-token:4` ; `dir <chemin absolu>` donne `<chemin>/src/config.py:aws-access-token:4`.
9. **Oxlint « honore `eslint-disable` », mais ne se comporte pas comme ESLint.** `// eslint-disable-next-line no-unused-vars` supprime la règle Oxlint, qui s'appelle `no-unused-vars`, mais pas `@typescript-eslint/no-unused-vars`, active chez ESLint. Le même commentaire donne donc des constants différents : 1 chez Oxlint, 2 chez ESLint sure ce corpus. ESLint signale aussi les directives inutiles, par des diagnostics sans `ruleId`.
10. **Secrets : la règle ne doit pas entrer dans l'empreinte.** La même valeur est `aws-access-token` pour un outil et `generic-api-key` pour l'autre ; c'est le hash de la valeur qui fait l'identité. Mais un sha256 tronqué à 64 bits d'un secret faible se retrouve par dictionnaire : il faudrait un HMAC avec une clé hors du dépôt (raisonnement, non testé).
11. **GitHub code scanning ignore les clés de `partialFingerprints` autres que `primaryLocationLineHash`** (source du §2, non revérifiée). Les propres consommateurs de Codebase peuvent exploiter son SARIF. Pour que GitHub déduplique, il faut un choix d'architecture : écrire sous cette clé, ou laisser GitHub la calculer.
12. **Piège Biome :** un `biome-ignore-end` sans `: raison` est une erreur de syntax qui laisse la suppression ouverte jusqu'à la fin du fichier.

## 6. Ce qui existe dans l'ancien dépôt

Lu dans `/home/user/codebase`, en lecture seule.

- **DEC-0017** (`work/decisions/DEC-0017-waivers.md`) : expiration obligatoire (90 jours par défaut), propriétaire obligatoire, règles verrouillées non excluables. Réutilisable tel quel.
- **DEC-0086** (`DEC-0086-portable-suppressions.md`, acceptée le 2026-12-07) :
  - l'empreinte y est « règle (vocabulaire DEC-0085), chemin, hash des lignes environnantes normalisées » ;
  - les exclusions durables vivent dans le contrat, et `duty switch` réécrit les commentaries ;
  - TRP-0001 constate que les empreintes d'un outil ne survivent pas à un changement d'outil, et demande des fixtures d'édition au-dessus, en dessous et dans les lignes.

  Le principe est réutilisable ; la définition de l'empreinte est à réviser. Chemin + lignes environnantes donne 47,8 % depuis le commit 1, contre 97,8 % pour symbol + nœud sans chemin.
- **`crates/codebase-rules/src/waivers.rs`** (117 lignes) : une exclusion s'y pose par règle (et project), jamais par empreinte.
  - Une exclusion expirée est une erreur qui nomme le propriétaire. Elle est active le jour de l'expiration et expirée le lendemain.
  - Exclure une règle verrouillée est une erreur.
  - Une exclusion sans effect est une info, désactivée en analyse partielle (`--staged`).

  La logique d'expiration, de verrouillage et d'« inutile » est réutilisable. Il manque l'appariement par empreinte, `path` et la cascade.
- **`crates/codebase-contract/src/schema.rs`, `Waiver`** : les champs rule, project, reason, created, expires et owner, avec `deny_unknown_fields`. À étendre avec `fingerprint`, `fallback` et `path`. `design/03` §7 prévoit un champ optionnel `match` pour une portée plus étroite : c'est la place naturelle de l'empreinte.
- **`crates/codebase-report/src/sarif.rs`** : `partialFingerprints["codebaseFinding/v1"]` est le sha256 de la règle, du code, du project, du chemin, du message et de l'occurrence. La ligne est exclude exprès. Le fichier traite aussi les limites de GitHub et `automationDetails.id`.

  Le squelette SARIF et le compteur d'occurrences sont réutilisables. L'empreinte elle-même échoue aux deux tests : le message est propre à l'outil, et le chemin change au renommage.
- **`crates/codebase-diagnostic`** : `Diagnostic` porte `rule`, `normalized_rule` et `range`, mais ni empreinte ni ancre. `normalized_rule` joue le rôle de la règle centrale, sans classe d'équivalence (voir 5.1).
- **`research/github-reporting-limits.md`, constant F6** : voir 5.11.

## 7. Effort estimé

Le prototype TS fait 1 254 lignes en tout : motor 206, rapprochement 20, CLI 162 ; le reste est fixtures, measures et démonstrations.

Estimation pour une version Rust dans Codebase (jugement, non mesuré) :

- **Noyau indépendant de l'outil**, en partie déjà dans l'ancien dépôt : 4 à 6 jours. Il couvre les clés, la normalisation, le hash, la cascade, le multiensemble, `baselineState`, le SARIF, `waivers.toml`, l'expiration et l'échec fermé.
- **Résolveur d'ancre par language** : environ 2 à 3 jours pour TS et JS sure ces 3 familles de règles, avec oxc ou tree-sitter, et environ 2 jours pour Rust. Il est à refaire pour chaque famille de règles, puisque chaque règle centrale déclare le nœud qu'elle désigne. Ce poste croît avec le nombre de règles.
- **Par adaptateur** : 1 à 2 jours si le motor et l'ancre existent. Il faut une table de règles avec sa classe d'empreinte (1 heure à une demi-journée par outil et jeu de règles), et un test de conformité entre outils sure fixture.
- **Migration des commentaries** (`duty switch`) : 2 à 3 jours pour deux outils, avec un test avant et après obligatoire (voir 5.12).
- **Secrets** : une demi-journée pour le hash de la valeur. Le point dur est de ne jamais écrire le secret.

## Limites

- **La fixture est petite** : 12 à 14 défauts, 9 commits, 3 règles centrales, 3 outils, un seul reformateur. Les taux sont des décomptes sure cette fixture, pas des estimations statistiques. Aucun corpus réel n'a été essayé.
- **Biais d'adjustment** : le niveau `neighbors` et la règle « niveaux stricts seulement pour les exclusions » ont été décidés après avoir vu des échecs sure la fixture. Les 100 % de H ne se généralisent pas.
- **La stabilité de 100 % entre outils suppose** les configurations alignées du spike 01 (`ignoreNull`, `^_`) et ce résolveur d'ancre. Si les outils divergent sure le fond d'une règle, l'empreinte ne le rattrape pas.
- **gitleaks et betterleaks ont la même origine** : leur accord ne prouve rien pour trufflehog ou detect-secrets, qui n'ont pas été refaits.
- **En Rust**, l'ancre est un motif textuel, et rustfmt n'a presque rien changé à la fixture.
- **Non vérifié** :
  - `biome-ignore-start` hors du cas testé ;
  - la lecture de `partialFingerprints` par un consommateur réel (GitHub ou un autre) ;
  - le rattachement d'une exclusion à un fichier renommé par la détection de similarité de git, piste pour D13.

## Verdict

**Réaliste sous conditions.** L'empreinte retenue est calculée par Codebase. Elle combine la règle, repliée en classe d'équivalence, le symbol englobant et le nœud normalisé, sans le chemin ; le rapprochement se fait par multiensemble.

Sure la fixture, elle a tenu dans 100 % des changements d'outil et 97,8 % des movements de code. Elle donne une base de référence juste, et des exclusions qui survivent au changement d'outil.

Trois conditions :

- payer un résolveur d'ancre par language et par famille de règles ;
- n'utiliser que les niveaux stricts pour tout ce qui masque un constant (base de CI, exclusions), avec un échec fermé en cas d'ambiguïté ;
- réviser la définition de DEC-0086 (chemin + lignes environnantes), la moins stable des variantes mesurées.

## Livrables

Dans `/home/user/codebase-spikes/12-empreintes/` :

- **le prototype** : `lib/fp.ts`, `lib/match.ts`, `bin/cb.ts` ;
- **les scripts** : `scripts/` (fixtures, évaluation, démonstrations, migration, secrets, Rust) et `run-all.sh` ;
- **les measures** dans `out/` :
  - `eval.md` et `eval-nofold.md` ;
  - `baseline-demo.md`, `waivers-demo.md`, `adversarial.txt` ;
  - `migration.txt`, `legacy-waivers.txt` ;
  - `secrets-eval.md`, `rust-eval.md`, `bench-fp.md` ;
  - `sarif/` et `waivers/`, les SARIF avec `partialFingerprints`, `baselineState` et `suppressions` ;
- **la fixture** : `work/repo`, le dépôt git, et `work/truth`.
