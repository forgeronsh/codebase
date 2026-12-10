# Spike 16-reconstruction : reconstruire un espace de travail chaud depuis un cache distant

Mesures du 2026-12-10. VM Linux 6.18, x86_64, 4 vCPU, 16 Go, partagée (load average 1 à 9 pendant les mesures ; `uptime` noté dans chaque fichier de `out/`). rustc/cargo 1.93.0 (profil minimal), bun 1.4.4, sccache 0.21.0 (binaire musl, sha256 vérifié contre le `.sha256` de la release), zstd par le module Python `zstandard` 0.26.0 (wheel PyPI, niveau 3, 2 threads ; sha256 du wheel noté `11a4300b…` mais non comparé à un condensat publié : « non vérifié »). Pas de binaire `zstd` ; aucun chiffre ci-dessous n'est en gzip.
Légende : **mesuré** (dans `out/`), **calculé** (à partir de mesures), **extrapolation**, **non vérifié**.

**Le réseau est une simulation.** `servers/store.py` (serveur HTTP de blobs, qui parle aussi un sous-ensemble de l'API Turborepo `/v8/artifacts/` et WebDAV) est placé derrière `servers/shaper.py`, un proxy TCP écrit pour le spike : seau de jetons partagé par sens, 20 ms ajoutées à chaque début de requête. Étalonnage mesuré : le « 100 Mbit/s » donne en pratique **≈ 84 Mbit/s** (150 Mo en 14,4 s) et le « 1 Gbit/s » **≈ 790 Mbit/s** (limite du proxy Python) ; 27 ms par requête au lieu de 5 sans proxy. Tout ce qui suit est donc à lire en « 100 » et « 1000 » nominaux, valeurs effectives 84 et 790. Aucun chiffre ne vaut pour un vrai réseau (pas de perte, un seul lien sans contention, une origine sur la même machine, un proxy Python).

## 1. Question posée

Une machine neuve (runner de CI, Mac mini de la flotte, conteneur d'agent) peut-elle reconstruire un espace de travail chaud depuis un cache distant plus vite que de tout refaire (installer les outils, retélécharger les dépendances, recompiler) ? Pour quelles couches, avec quel format pour l'état de build Rust, et où est le point de rupture ? Qui écrit dans ce cache et comment éviter l'empoisonnement ? Quel rôle pour Codebase ?

## 2. Ce qui a été fait

**Banc.** `servers/store.py`, `servers/shaper.py`, `servers/ctl.sh` (compteurs d'octets/requêtes du proxy) ; `scripts/warm.py` (client : formats archive, CAS, unités, couches) ; `scripts/exp-build.sh`, `matrix-c1*.sh`, `sccache-run.sh`, `anatomy.sh`, `summ.py`. Sorties dans `out/` (un fichier par mesure, `*.cargo.txt` = sortie de cargo avec `CARGO_LOG=cargo::core::compiler::fingerprint=info`).

**Sous-ensemble Rust.** Clone du dépôt `/home/user/codebase` (clone superficiel, `--local` ignoré), toolchain 1.93.0, commande de référence `cargo test --no-run --locked -j2 -p codebase-diagnostic -p codebase-cache` (profil de test, debug complet par défaut). 92 unités compilées à froid, `target/` de 1 443 Mo (1 189 Mo sans `incremental/`), 976 fichiers hors incremental. Pourquoi représentatif : `codebase-diagnostic` apporte `regex`, `jsonschema`, `schemars`, `serde` (4 proc-macros, des build scripts, ≈ 100 dépendances) ; `codebase-cache` apporte `prost`, `sha2` ; les deux dépendent (directement ou non) de `codebase-model` et `codebase-contract`. C'est un mélange réaliste de bibliothèques, proc-macros, build scripts et exécutables de test, mais petit (62 s à froid) : il ne dit rien de l'échelle d'un gros dépôt.
**Deux commits réels voisins** : C1 = `6b7a6dd`, C2 = `ab7437c` (touche `codebase-contract` et `codebase-diagnostic`, `Cargo.lock` inchangé ; `contract` → `model` → `diagnostic` recompilent, `cache` non).
**Machine vierge simulée** : `CARGO_TARGET_DIR` neuf, dépôt recloné dans un autre chemin absolu (`work/new/m/n/o/repo2` contre `work/orig_repo`), `CARGO_HOME` et `RUSTUP_HOME` neufs (couches restaurées depuis le distant). Critère de réussite : `cargo test --no-run` compile 0 unité (relevé aussi : temps et octets au proxy).
**Formats comparés** : (a) archive `tar.zst` du `target/` par clé ; (b) CAS fichier par fichier (sha256 du contenu, blob zstd individuel, manifeste, 16 connexions) ; (c) sccache 0.21.0 avec WebDAV (`SCCACHE_WEBDAV_ENDPOINT`, `SCCACHE_WEBDAV_DISABLE_CREATE_DIR`, doc `docs/Webdav.md` v0.21.0 : WebDAV est listé comme backend, avec bazel-remote, ccache HTTP et Gradle) ; (d) cache de sorties de tâches à l'API Turborepo (`PUT/GET/HEAD /v8/artifacts/{hash}`, jeton Bearer ; mon serveur n'a pas été testé avec le vrai client turbo : forme reprise du spike 02) avec une tâche par unité cargo.
**TS.** `/home/user/linear` cloné ; `bun install --frozen-lockfile --ignore-scripts` (586 paquets), `bun run lint` (oxlint) comme vérification légère.

## 3. Matrice de capacités

Rust, C1, machine vierge simulée, `CARGO_HOME` au même chemin que l'origine, sources plus anciennes que les sorties (voir §5). 2 répétitions, valeurs « 1000 / 100 » nominaux. Temps = restauration seule, suivi de `cargo test --no-run` qui compile **0** unité sauf mention (c).

| Critère | (a) archive `target/` | (b) CAS par fichier | (c) sccache + WebDAV | (d) sorties de tâches, 1 par unité (API Turborepo) |
|---|---|---|---|---|
| Temps à chaud, 1000 / 100 | **3,0 / 27,3 s** (sans incremental) ; 4,0 / 36,2 s (avec) | 4,2 / 22,6 s | 13,6 / 20,1 s cargo total (dont la compilation locale des 45 invocations non cachables) | **2,6 / 21,2 s** |
| Octets transférés (C1 complet) | 264,5 Mo (sans incr), 364,9 Mo (avec) | 265,1 Mo, 701 requêtes | 89 hits : 107,6 Mo, 91 requêtes ; + compilation locale de 45 invocations | 257,9 Mo, 198 requêtes |
| Mise à jour C1 → C2 sur machine qui a C1 | 264,7 Mo (tout) : 3,3 / 25,5 s | **81,4 Mo**, 30 requêtes : 2,4 / 10,0 s | 3 échecs sur 89 : 96 Mo lus, 11,7 Mo écrits, 17,6 s cargo | 17 unités sur 197, 71,6 Mo (**calculé** à l'ingestion, non retéléchargé) |
| Justesse (0 recompilation après restauration) | oui | oui | non : 45 invocations jamais cachées (bin, proc-macro, build scripts, tests) | oui |
| Dépendance aux chemins absolus | `CARGO_HOME` doit être identique (sinon tout recompile) ; chemin du dépôt indifférent | idem (mêmes fichiers) | clé dépend des chemins : sans `SCCACHE_BASEDIRS`, 84/89 hits à un autre chemin de dépôt, 0/89 à un autre `CARGO_HOME` ; avec `BASEDIRS` listant les racines : 73/89 puis 89/89 | idem (a) |
| Serveur nécessaire | non (un magasin d'objets suffit) | non (magasin d'objets + manifeste) | oui (WebDAV/S3/HTTP) | oui (API Turborepo ou REAPI) |
| Granularité | tout ou rien | fichier (dédoublonnage 67 % des octets bruts, 69 % des compressés entre C1 et C2) | invocation rustc | unité cargo (91 % des unités identiques C1/C2, 72 % des octets compressés) |
| Risque d'empoisonnement | élevé (une archive opaque, un auteur) | faible pour le contenu (haché), élevé pour le manifeste | élevé (valeur libre sous une clé d'entrée) | élevé (clé d'entrée, contenu non vérifiable) |

Couches, TS et reconstruction partielle : voir §8 et §4.

## 4. Ce qui se normalise bien, ce qui perd de l'information

**Se normalise bien.**
- L'intention « réchauffer » se décrit par couche (outils, dépendances, état de build, état TS) avec, pour chacune, une clé (lock + toolchain + commit), un backend et une rétention. Les couches outils et dépendances sont des archives opaques sans état.
- Octets et requêtes sont comparables entre formats, car tout passe par du HTTP de blobs ; dans REAPI, le manifeste (b) est l'`ActionResult` (liste de fichiers + digests) et les blobs le CAS : la forme existe déjà dans `crates/codebase-remote` (`FindMissingBlobs`, lecture/écriture de blobs, `GetActionResult`) et DEC-0054 (une clé, un enregistrement).
- Compression : zstd 3 divise l'état de build par 4,5 (1 189 Mo → 264 Mo) ; les couches déjà compressées (crates, bun) ne gagnent presque rien (52 → 34,5 Mo ; bun 107 → 50,5 Mo contre 51,8 Mo pour le zip officiel).

**Perd de l'information.**
1. **`CARGO_HOME` fait partie de l'identité des unités.** Restauré sous un autre chemin, tout le `target/` est jugé périmé : 103 lignes `dirty: PathToSourceChanged`, 92 unités recompilées, 83 s (`out/a-keep-fresh-1000.*`, `v1-samews-newch.*`). Le chemin du dépôt, lui, est indifférent (`v2-newws-samech` : 0 compilation, 0,15 s). Il faut donc un `CARGO_HOME` à chemin fixe dans la politique.
2. **Les mtimes décident de la fraîcheur des crates du dépôt.** Sources fraîchement clonées plus récentes que les sorties restaurées avec mtimes d'origine : 5 crates du dépôt (`contract`, `model`, `tools`, `cache`, `diagnostic`) recompilent, 19,5 s (`StaleItem(ChangedFile…)`, `v3-fresh-src-keep`). Corrigé en restaurant avec mtime = maintenant, ou en vieillissant les sources (`v4`, `v2` : 0 compilation). Le CAS doit donc stocker ou rejouer l'ordre des mtimes ; REAPI ne porte pas les mtimes dans `OutputFile` (non vérifié ; `NodeProperties.mtime` existe dans les versions récentes selon ma mémoire : non vérifié).
3. **L'identité d'une unité dépend de l'invocation.** Restaurer la fermeture de dépendances de `-p codebase-model` (34 crates, 70,8 Mo, soit 27 % de l'état) depuis un état produit par `-p codebase-diagnostic -p codebase-cache` ne suffit pas : cargo cherche `memchr-03a4…` alors que l'état contient `memchr-3656…` (la fiche d'empreinte manque, `fingerprint error … failed to read …/lib-memchr`) ; 7 unités recompilent (`memchr`, `schemars`, `serde`, `serde_json`, `contract`, `model`, `tools`), puis 5 pour `-p codebase-cache` (`out/p-*.compiled`). Cause : l'unification des features se fait par invocation. Une CI qui lance 2 tâches sur 10 ne retrouve ses unités que si l'état a été produit avec la même sélection de paquets (ou avec `--workspace`).
4. Les exécutables de test, les build scripts et les proc-macros ne se cachent pas dans sccache : 45 invocations sur 134 « not cacheable » (19 `bin`, 16 `crate-type`, 5 `proc-macro`, 3 sondes `-`, 2 `missing input`), cohérent avec la doc (« Crates that invoke the system linker cannot be cached »). C'est le plancher : 13 à 20 s de compilation locale quel que soit le débit.
5. L'état incrémental (`debug/incremental/`, 320 Mo bruts, 100 Mo compressés) n'est pas une sortie de tâche (DEC-0063) ; l'inclure coûte +38 % d'octets (364,9 contre 264,5 Mo) et n'apporte rien à la justesse mesurée. sccache refuse `CARGO_INCREMENTAL=1` : j'ai utilisé `CARGO_INCREMENTAL=0` pour (c).
6. TS : tout se normalise (archive de `node_modules` ou du cache bun), mais la restauration distante ne bat pas l'installation à froid dans ce banc (§8).

## 5. Surprises et pièges

- **Le build local de ce sous-ensemble est court** (55,8 s et 69,4 s à froid, `-j2`) ; avec des couches Rust+bun qui totalisent 571 Mo compressés, la restauration à 84 Mbit/s effectifs (≈ 51 à 57 s) ne gagne que 25 à 35 % sur 79 s de tout-à-froid. À 790 Mbit/s : 7 s contre 79.
- **Un bug de mon outil** : un `ZstdDecompressor` partagé entre threads a corrompu des blobs (`Data corruption detected`) ; les premières mesures CAS et unités étaient fausses (conservées dans `out/broken-first-run/`), refaites après correction.
- `SCCACHE_BASEDIRS` ne marche que si **chaque racine différente est listée** : j'ai d'abord donné `work/` (parent commun) et rien n'a changé (les noms de dossiers sous `work/` diffèrent encore) ; avec les quatre racines (deux `CARGO_HOME`, deux dépôts) : 73 hits au premier passage, 89 ensuite. Les 16 échecs restants ne sont pas diagnostiqués.
- sccache : le premier passage d'un nouveau chemin de dépôt rate les 5 crates du dépôt (84/89 sans `BASEDIRS`) ; elles sont écrites puis rejouées (89/89 au passage suivant).
- Les temps de `cargo` après restauration (0,1 à 0,5 s) incluent le chargement du cache de pages : la première lecture est parfois à 1 s.
- Dans cet environnement le proxy sortant est très rapide pour crates.io, npm et static.rust-lang.org : `cargo fetch` complet (301 Mo sur disque) 2,9 s, `bun install` 4,5 s, toolchain 9 à 12 s. **Les chemins « à froid » sont donc rapides ici**, ce qui défavorise le cache distant ; sur un runner derrière un registre lent, c'est l'inverse. À mesurer dans le vrai environnement avant de décider.
- `BUN_OPTIONS=--smol` est positionné dans l'environnement de la machine : possible effet sur le temps de `bun install` (non isolé).
- Le serveur de blobs et le proxy sont en Python : le « 1 Gbit/s » est limité à ≈ 790 Mbit/s par le proxy lui-même.

## 6. Effort estimé pour un adaptateur de ce type

- **Hydratation par archive de couches (outils, dépendances, état de build par clé), backend objet** : 3 à 5 jours (client HTTP, clé lock+toolchain+commit, zstd, vérification de hash, règles de chemin et de mtime). C'est ce que `scripts/warm.py` fait, en ≈ 250 lignes de prototype.
- **CAS + manifeste adossé à REAPI** (réutilise `codebase-remote`) : 1 à 2 semaines, dont la reconstruction des mtimes, le choix des fichiers (exclusion de `incremental/`, de `.cargo-lock`), la parallélisation et le contrôle des chemins.
- **Adaptateur sccache** (config `RUSTC_WRAPPER` + variables + `BASEDIRS` calculés + `CARGO_INCREMENTAL=0`) : 2 à 3 jours ; il ne remplace pas le reste (45 invocations non cachables).
- **Tâches par unité (d)** : plus lourd que (b), car l'unité cargo n'est pas exposée sur le canal stable : `cargo build --unit-graph` est instable (`error: the --unit-graph flag is unstable`, mesuré sur 1.93.0), j'ai dû grouper les fichiers du `target/` par nom d'unité et dériver les clés à partir de `cargo metadata`. Compter 2 à 4 semaines pour un vrai modèle, sans compter le serveur.
- Un serveur REAPI maison (DEC-0026) : hors périmètre ici ; je n'ai pas lancé bazel-remote (pas de binaire téléchargé, pas de client gRPC testé).

## 7. Verdict

**Réaliste sous conditions** : reconstruire depuis un cache distant bat le tout-à-froid dès que le débit effectif dépasse ≈ 35 Mbit/s pour l'état de build (≈ 60 Mbit/s pour toute la machine) sur un builder de la puissance de celui-ci, à condition de fixer `CARGO_HOME` à un chemin identique, de rejouer les mtimes, de ne restaurer que les sorties de la même sélection de paquets, de vérifier les hashs et de ne laisser écrire que les références de confiance.

## 8. Anatomie d'une machine neuve

Secondes par couche, 2 répétitions chacune, `-j2`, machine chargée (load 0,4 à 5). « Reconstruit » = téléchargement + décompression + extraction depuis le distant simulé, un seul lien. Tailles brutes / zstd-3.

| Couche | Brut / zstd | À froid | Reconstruit à 1000 (≈ 790) | Reconstruit à 100 (≈ 84) |
|---|---|---|---|---|
| Toolchain Rust 1.93.0 minimale (`rustup toolchain install --profile minimal`) | 599,6 Mo / 190,9 Mo | 9,7 ; 9,2 ; 11,7 s | 1,9 ; 2,0 s | 18,4 ; 18,4 s |
| bun 1.4.4 (binaire) | 107,3 Mo / 50,5 Mo | 3,0 ; 4,6 s (curl+unzip du zip officiel, 51,8 Mo, sha256 vérifié) | 0,6 ; 0,6 s | 4,9 ; 4,9 s |
| Dépendances cargo (`cargo fetch --locked`) : index + .crate | 52,1 Mo / 34,5 Mo | 2,8 ; 2,9 ; 2,9 s (301 Mo sur disque, sources extraites) | 0,45 ; 0,43 s | 3,4 ; 3,4 s |
| Dépendances cargo avec sources extraites | 286 Mo / 65,3 Mo | idem | 1,75 ; 1,65 s | 6,3 ; 6,3 s |
| État de build Rust (a) archive sans incremental | 1 189 Mo / 264,5 Mo | 55,8 ; 69,4 s | 3,1 ; 3,0 s | 27,1 ; 27,4 s |
| État de build (a) archive avec incremental | 1 509 Mo / 364,9 Mo | idem | 4,1 ; 3,9 s | 36,2 ; 36,2 s |
| État de build (b) CAS fichier par fichier | 1 188 Mo / 265,1 Mo | idem | 4,1 ; 4,3 s | 22,5 ; 22,8 s |
| État de build (d) unités | 1 191 Mo / 257,9 Mo | idem | 2,7 ; 2,5 s | 21,1 ; 21,2 s |
| État de build (c) sccache, cargo complet | 107,6 Mo lus | idem | 13,6 s (89 hits) | 19,8 ; 20,3 s |
| TS : `node_modules` (586 paquets) | 990,6 Mo / 253,0 Mo | `bun install` 4,45 ; 4,51 s | 4,8 s | 28,3 s |
| TS : cache bun | 973 Mo / 252,7 Mo | idem (0,34 ; 0,48 s si le cache est présent) | 8,5 s | 32,3 s |

Totaux d'une machine Rust+bun (formats (a) sans incremental) : à froid ≈ 10,2 + 2,9 + 3,8 + 62,6 = **79,5 s** ; reconstruit à 1000 ≈ 1,95 + 0,6 + 1,7 + 3,05 = **7,3 s** ; à 100 ≈ 18,4 + 4,9 + 6,3 + 27,3 = **56,9 s** (avec (d) : 50,8 s). Octets : 190,9 + 50,5 + 65,3 + 264,5 = 571 Mo, soit 54 s de lien à 84 Mbit/s effectifs : le temps est dominé par le lien, pas par zstd.
Vérification après restauration : `bun run lint` passe (rc 0, 1,5 s) avec un `node_modules` restauré dans un autre chemin de clone.
Mise à jour C1 → C2 : local incrémental 14,9 s (3 crates recompilées) contre CAS 2,4 s (1000) / 10,0 s (100), archive complète 3,3 s / 25,5 s.
Reconstruction partielle (`-p codebase-model`, 34 crates, 70,8 Mo en CAS / 68,7 Mo en unités) : 1,4 s / 6,2 s (CAS), 0,9 / 5,9 s (unités) de restauration, puis 11 à 12 s de compilation de 7 unités (§4.3), contre 19,1 s à froid (19,6 ; 18,6 s, 33 unités) : gain réel seulement à 1000 (13 s contre 19 s), nul à 100 (17 à 18 s contre 19 s).

### Point de rupture (extrapolation, modèle linéaire à partir des mesures ci-dessus)

Le cache distant gagne si `T_dist = 8·S / B + t_x + n·l/p < T_local`, avec `S` octets compressés, `B` débit effectif (bit/s), `t_x` ≈ 0,5 à 3 s (décompression et écriture mesurées au débit le plus haut), `n` requêtes, `l` = 20 ms, `p` = parallélisme (≈ 0,9 s pour 700 requêtes à 16 connexions : négligeable à ce grain).
- `B_min = 8·S / (T_local − t_x)` : état de build seul, `S` = 264,5 Mo, `T_local` = 62,6 s → **≈ 34 Mbit/s** ; machine entière, 571 Mo contre 79,5 s → **≈ 59 Mbit/s**.
- Taille maximale à `B` fixé : `S_max = B·(T_local − t_x)/8` : à 84 Mbit/s, ≈ 810 Mo pour la machine entière (≈ 650 Mo pour l'état de build).
- Le rapport `S/T_local` (≈ 4,2 Mo par seconde de compilation) fixe le seuil quelle que soit la taille du dépôt, si les deux croissent ensemble. Sur un builder 4 fois plus rapide (`T_build` ≈ 15 s) : `B_min` ≈ 146 Mbit/s pour l'état de build : à 100 Mbit/s le cache distant y perd. sccache a un plancher de 13 à 20 s (invocations non cachables) : il ne gagne que si `T_local` le dépasse largement.
- TS (mesuré) : l'installation à froid (4,5 s) bat la restauration de `node_modules` à 100 (28 s) et égale celle à 1000 (4,8 s) dans ce banc ; extrapolation : n'a de sens que derrière un registre npm lent.

## Annexe A. Écriture et confiance (question 5)

Cadre : DEC-0027 (acceptée côté client seulement) : seules les références de confiance écrivent (`[remote] write = "trusted"`, `trusted_refs`), « la barrière est le credential donné au workflow » ; la moitié serveur (revendications OIDC, espace par PR, builds de release hors cache) n'est pas construite. DEC-0026 : REAPI v2 + bazel-remote. DEC-0063 : un `target/**` partagé n'est pas une sortie de tâche.

Mesuré :
- **Le contenu adressé par hash protège l'octet, pas l'intention.** Un blob forgé stocké à l'adresse d'un autre est refusé par le client CAS : `HASH MISMATCH for blob 08e65e7c…` (`out/q5-forged-blob.txt`).
- **cargo ne vérifie rien du contenu.** Un rlib de `memchr` remplacé par 100 octets aléatoires dans un `target/` restauré : `cargo test --no-run` ne signale rien et ne compile rien (0 unité, 0 erreur). Tout contrôle d'intégrité doit être fait par la couche de restauration.
- Les clés du format (a) (archive) et (d) (unités, sccache) sont des **hachages d'entrées, pas de sorties** : un agent qui a le droit d'écrire peut déposer n'importe quel octet sous une clé légitime ; il ne peut pas être détecté par le lecteur sans signature ni recompilation.

Proposé (raisonnement, non testé) :
1. Écriture réservée aux références de confiance (DEC-0027), identité par OIDC côté serveur, jeton en lecture seule pour les PR et agents ; une PR lit le cache de confiance, écrit éventuellement dans son propre espace de noms jamais lu par une autre branche.
2. Le hash suffit pour le **contenu** (format CAS) ; il ne suffit pas pour le **lien entrée → sortie**. Ce qu'il faut signer : le manifeste ou l'`ActionResult` (clé d'entrée, liste (chemin, digest, mode), toolchain, `key_schema`, référence et commit de l'auteur, date), par une clé de la CI de confiance ; le lecteur vérifie la signature puis chaque blob. Les blobs n'ont pas à être signés.
3. Les builds de release ne lisent pas le cache distant (DEC-0027) : un `target/` empoisonné ne peut pas entrer dans un artefact publié.
4. Rétention et rotation par clé de signature ; un cache compromis se purge en révoquant la clé.

## Annexe B. Rôle de Codebase et politique (question 6)

Commande proposée : `codebase hydrate [--layers tools,deps,build,ts] [--from <backend>] [--only <crates>] [--dry-run] [--json]` (ou `codebase install --warm`), à côté de `codebase install` qui reste le chemin à froid. `--json` rend, par couche, `source` (distant/froid), octets, secondes, unités reconstruites et recompilées.

Politique dans `.codebase/hydrate.toml` (proposition) :
```toml
schema = 1
[backend]            # lecture seule par défaut ; l'écriture suit DEC-0027
kind = "reapi"       # ou "http-objects"
url  = "https://cache.example.test"
verify = "signature+hash"
[env]                # identité des unités cargo : doit être identique sur toutes les machines
cargo_home = "/opt/codebase/cargo"
mtime = "restore-now"
[layers.tools]  key = "tools.lock"                         retention = "90d"
[layers.deps]   key = ["Cargo.lock", "bun.lock"]            retention = "30d"
[layers.build]  key = ["Cargo.lock", "toolchain", "commit"] format = "cas"
                scope = "same-package-selection"  exclude = ["debug/incremental/**"]  retention = "14d"
[policy]  write = "trusted"  min_bandwidth_mbit = 60   # sous ce seuil : repli à froid
```
`min_bandwidth_mbit` découle du point de rupture : un sondage de débit au démarrage choisit « distant » ou « froid » par couche.

Ce que Codebase fait : lire la politique, calculer les clés (lock + toolchain + commit, DEC-0054 : une clé), télécharger les blobs manquants (`FindMissingBlobs`/lecture déjà dans `codebase-remote`), vérifier signature et hashs, poser les chemins (`CARGO_HOME` fixe, mtimes), puis lancer le check « rien à recompiler » (`cargo test --no-run` pour la même sélection de paquets que la CI) et rapporter l'écart. Ce qui reste aux outils : sccache (cache des unités compilées inter-commits, utile en complément pour les dépendances, plancher de 45 invocations non cachables), turbo/moon (cache de sorties de tâches au niveau tâche, qui n'est pas le `target/` complet : DEC-0063), cargo (fraîcheur, empreintes), bun (son propre cache et installation). La décision « tâche sautée » reste celle du spike 13 ; le partage entre worktrees d'une même machine celle du spike 14.

## Fichiers

`servers/` (magasin, proxy), `scripts/` (outil et mesures), `out/` (toutes les sorties ; `out/broken-first-run/` = mesures invalides conservées pour mémoire ; `out/sccache-*.md` = docs sccache 0.21.0 citées). Nettoyage fait : `target/`, clones, caches, binaire sccache, venv, magasin distant supprimés ; tous les serveurs arrêtés.
