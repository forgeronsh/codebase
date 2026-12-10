# Spike 10-tools : la toolchain interchangeable (own / proto / mise)

> Rapport rendu en texte par l'agent du spike (l'écriture du fichier lui a été refusée) et versé ici par l'orchestrateur, sans modification de fond.

Measures du 2026-12-10. Tout chiffre ci-dessous a été mesuré ici ; le reste est marqué « non vérifié ».

## 1. Question posée

Peut-on figer des outils (node, bun, un outil npm, un binaire, Python, Rust) dans `.codebase/tools.toml` et `.codebase/tools.lock`, puis les installer (`codebase install`) et les exécuter à la version figée (`codebase exec -- <outil>`) derrière trois providers interchangeables : notre provider (le binaire `codebase` de l'ancien dépôt), proto et mise ? Que coûte chaque provider (temps, disque, surcoût d'exec), que sait-il faire, et comment s'amorce-t-il ?

## 2. Ce qui a été fait

Environment : Linux 6.18 (VM), x86_64, 4 vCPU, 16 Go, machine partagée. Le proxy ré-signe github.com et registry.npmjs.org ; nodejs.org et static.rust-lang.org passent en direct. Détail dans `out/versions.txt`.

- **Notre provider.**
  - Lu : `docs/tools.md`, `exec.md`, `fetch.md`, `store.md`, `cli.md`, `registry/tools/` (README, node, bun, oxfmt, prettier), DEC-0018 à DEC-0021.
  - Build `cargo build --release --locked -p codebase -j3`, cible dans le dossier du spike via `CARGO_TARGET_DIR` : 3 min 07 s réel, binaire 29,8 Mo, cible 485 Mo, puis `cargo clean`.
  - Essayé dans un dépôt de test (manifests de `registry/tools/` copiés, original intact) : `codebase tool add node@24.24.0` (2,7 s), `setup`, `exec -- node --version`, `exec --strict`, `exec --print-identity`, `doctor`.
- **proto 0.64.2**, installé dans le dossier du spike depuis la release GitHub (sha256 vérifié) : `.prototools`, `install`, `lock` (`.protolock`), `bin`, `run`, `exec`, `trust`, plugins TOML pour oxfmt et prettier.
- **mise 2026.12.6**, idem : `mise.toml`, `install` (`--locked`), `exec`, `env --json`, `bin-paths`, `mise.lock`, backends `npm:` et `http:`.
- **Wrapper `cbt`** (`cbt/cbt.ts`, environ 640 lignes) : lit `tools.toml`, écrit le lock (`cbt lock`), génère la config du provider dans `.codebase/gen/<provider>/` (`cbt gen`), expose `install`, `exec -- …`, `which`, `verify` (compare le lock du provider au lock neutre) et `drift` (fichiers natifs à la racine qui contredisent `tools.toml`). Provider : `--provider own|proto|mise` ou `CBT_PROVIDER`. Usage : `cd proj && CBT_BIN=<dossier de codebase, proto, mise> bun ../cbt/cbt.ts lock | install | exec --provider mise -- node --version`.

### Le fichier neutre

Versions exactes uniquement (`X.Y.Z` validé) :

```toml
schema = 1
platforms = ["linux-x64-gnu", "darwin-arm64", "windows-x64"]
[tools.node]    version = "24.24.0"
[tools.bun]     version = "1.4.5"
[tools.uv]      version = "0.13.13"
[tools.python]  version = "3.13.5", build = "20250612"   # tag python-build-standalone : fait partie du pin
[tools.rust]    version = "1.93.0"                       # profile, components
[tools.prettier] version = "3.10.2", source = "npm", requires = ["node"]
[tools.oxfmt]   version = "0.82.0", source = "url", url = "https://…/oxfmt_v{version}/oxfmt-{triple}.{ext}", bin = "oxfmt"
```

Les outils connus ne portent que leur version : leurs règles de téléchargement sont dans le catalogue du motor (le rôle de `registry/tools/`). Un outil inconnu déclare son URL modèle. Le lock (`[[tool]]`, `[tool.platform.<id>]` : `url`, `sha256`, `verified`) a la même forme que `codebase.lock`. `cbt lock` : 5,1 s pour 7 outils × 3 plateformes (fichiers de sommes quand le vendeur en publie, sinon téléchargement et hash, marqué `tofu`). Les sommes darwin et windows de bun sont identiques à cells que mise écrit. L'installation sure macOS et Windows n'a pas été essayée (non vérifié).

## 3. Matrice de capacités

| Capacité | own (`codebase`) | proto 0.64.2 | mise 2026.12.6 |
| --- | --- | --- | --- |
| node, bun, uv | oui (manifests ; node, bun mesurés, uv manifeste écrit ici) | oui (natif) | oui (natif) |
| npm (avec node) | oui | oui | oui |
| Outil npm (prettier) | particle : tarball figé en sha256, binaire `prettier.cjs`, pas de dépendances résolues | particle : plugin TOML sure le tarball, pas de bit exécutable (`proto run prettier` : « Permission denied ») | oui : backend `npm:` avec lock par outil (`aube-lock.yaml`, intégrité sha512) |
| Binaire GitHub (oxfmt) | oui (URL + sha, binaire non renommable) | particle : plugin TOML à écrire + `trust`, binaire non renommé | oui : backend `http:` avec `platforms.*` et `rename_exe` ; `github:` passe par l'API, refusée ici, non essayé |
| Python | non : archive refusée (CBK-0480) ; contourné par uv (hybride) | oui (build 20250612, même sha que le lock neutre) | oui (build 20250723 `install_only_stripped`) |
| Rust | non (`rust = { from = "rust-toolchain.toml" }` ; contourné par rustup-init épinglé en sha256) | particle : appelle `rustup`, ignore `RUSTUP_HOME` pour localiser (`proto exec` échoue), échoue si `CARGO_HOME` est déplacé, profil par défaut (1 325 Mo) | particle : appelle `rustup`, pose `RUSTUP_TOOLCHAIN`, profil par défaut (1 325 Mo) |
| Vérification sha256 | oui, toujours, même hors ligne ; refus mesuré (CBK-0469) | oui ; refus mesuré | oui ; refus mesuré |
| Lockfile | `codebase.lock` : URL + sha256 + `verified` + hash du manifeste | `.protolock` : os/arch/libc + sha256, pas d'URL, rien pour rust | `mise.lock` : URL + checksum (parfois blake3), rien pour rust ni les URL npm |
| Lock multi-plateforme | oui (liste `platforms`) | oui (`--platform`) | oui (83 cibles, lent à froid) |
| Hors ligne après installation | oui (`exec` sans réseau ; `setup --offline` depuis les téléchargements gardés : 1,6 s pour 5 outils) | oui (`install` et `exec` ok réseau coupé, mesuré) | `exec` oui ; `mise install` à chaud échoue (exit 1) sauf `--locked` ou `MISE_LOCKFILE=false` |
| Multi-plateforme déclaré | 8 plateformes ; CI Windows/macOS décrite dans la doc (non vérifié ici) | macOS, Linux, Windows (assets présents, non vérifié ici) | idem |
| Shims / exec | `exec` seulement (DEC-0020), `--strict` | shims, `run`, `exec`, `activate` | shims, `exec`, `activate`, `env` |
| Activation du shell | non (reportée) | oui | oui |
| Par project ou machine | machine (`$CODEBASE_HOME/tools/<outil>/<version>/<plateforme>`, lecture seule) | machine (`PROTO_HOME`) | machine (`MISE_DATA_DIR`) |
| Environment strict | oui (`exec --strict`) | non | non |
| Identité de toolchain (clé de cache) | oui (`--print-identity`) | non | non |
| Licence | Apache-2.0 (Cargo.toml de l'ancien dépôt) | MIT (LICENSE lu) | MIT (LICENSE lu) |
| Amorçage | c'est le motor | `.tar.xz` 13,3 Mo (ou zip Windows) ; `proto` + `proto-shim` côte à côte | tar.gz 65,5 Mo (multi-membres), `.tar.xz`, `.tar.zst`, ou binaire brut 205,8 Mo |

### Measures

Méthode : une passe à froid (home et cache vides), cinq à chaud, `date` autour de `cbt install` ; 7 outils, linux-x64 ; `out/bench-install-*.txt`, `out/disk-breakdown.txt`. Une seule measure à froid par provider, via le proxy : ordre de grandeur, pas de statistique.

| | own | proto | mise |
| --- | --- | --- | --- |
| Installation à froid | 20,4 s | 19,2 s | 25,1 s |
| À chaud | 0,06 s (0,06 à 0,07) | 1,0 s (1,00 à 1,15) | 2,33 s la 1re, puis 0,26 à 0,37 s |
| Disque après installation | 1 244 Mo | 2 336 Mo | 2 163 Mo |
| dont Rust | 642 Mo (minimal + rustfmt + clippy) | 1 325 Mo (profil par défaut) | 1 325 Mo |
| hors Rust | 603 Mo (store 369 + téléchargements gardés 130 + Python 108) | 1 011 Mo (outils 758, cache 220, plugins 33) | 838 Mo (installs 475, cache 360) |

Le « à froid » de own inclut le contournement TLS (section 5), Python par uv et Rust par rustup-init : ce n'est pas `codebase setup` seul. Le « à chaud » de mise a été mesuré avant l'ajout de `--locked` dans `cbt`.

Surcoût d'exec, `node --version`, N = 40, médiane (`bench/exec.ts`, hyperfine absent) :

| Variante | médiane | surcoût vs direct (3,3 ms) |
| --- | --- | --- |
| own : `codebase exec` (et `--strict`) | 6,1 ms | +2,8 ms |
| proto : shim / `run` / `exec` | 60,8 / 62,6 / 76,8 ms | +57,5 / +59,3 / +73,5 ms |
| mise : shim / `exec` | 15,2 / 46,7 ms | +11,9 / +43,4 ms |
| `cbt exec` (own / proto / mise) | 22,0 / 17,2 / 17,9 ms | +18,8 / +14,0 / +14,7 ms |

Le surcoût de `cbt exec` vient du script TypeScript (lecture TOML et lock), pas des providers : Bun seul démarre en 3,1 ms. PATH et shims sont calculés une fois à l'installation (`resolved.json`).

## 4. Ce qui se normalise bien, ce qui perd de l'information

Se normalise bien :
- Épingler une version exacte et obtenir un PATH : les trois répondent à `install` puis `exec`, les sept outils relus à la bonne version.
- Le lock URL + sha256 + méthode : généré sans provider (5 s) ; il alimente directement `codebase.lock` de own. Pour mise, URL et sommes de node, bun, uv, oxfmt sont identiques (`out/verify-mise.txt`).
- Le refus d'une some altérée : mesuré chez les trois (`out/tamper.txt`).

Perd de l'information ou diverge (`cbt verify`, `out/verify-*.txt`) :
- **Le choix de l'archive n'est pas neutre.** node : lock neutre en `tar.gz` (sha `dde10a3a…`), proto télécharge le `tar.xz` (sha `e18f625c…`), même contenu, sha différents. bun : le manifeste de l'ancien dépôt prend les assets `-baseline` en x64, proto et mise prennent l'asset standard (le standard a été retenu).
- **Python 3.13.5 n'est pas un artefact unique.** Trois builds : proto 20250612, mise et uv 20250723 `install_only_stripped` (uv via `releases.astral.sh`, un hôte de plus). Le tag de build doit faire partie du pin. mise écrit un checksum `blake3:` pour Python et oxfmt.
- **Rust n'est verrouillé ni par proto ni par mise.** Dans le lock neutre, seuls rustup-init (1.29.3, sha256) et la version sont épinglés ; les components sont téléchargés par rustup. Le sha256 de `channel-rust-1.93.0.toml` existe et pourrait être épinglé (non fait).
- **Le nom du binaire.** own et le plugin TOML de proto exposent `prettier.cjs` et `oxfmt-x86_64-unknown-linux-gnu` : `exec -- prettier` échoue, ou tombe sure un autre prettier du PATH de la machine (obtenu : 3.8.1 au lieu de 3.10.2). `cbt` crée des shims nommés comme `tools.toml`.
- **L'environment ajouté par le provider** (mise pose `RUSTUP_TOOLCHAIN`, `CARGO_HOME`) n'a pas d'équivalent neutre ; `cbt` le relaie à la main.
- **Les dépendances npm.** mise écrit un lock complete par outil ; own et proto n'ont que le sha256 du tarball, suffisant pour prettier (1 entrée), pas pour eslint (78 entrées mesurées avec `npm install --package-lock-only`, eslint 10.16.0).

## 5. Surprises et pièges

Notre provider (reproduits, avec code d'erreur) :
1. **TLS.** `codebase` ne fait pas confiance au proxy ré-signeur (CBK-0460, `UnknownIssuer`) : rustls avec racines intégrées, aucun bundle de CA personnalisé (annoncé dans `docs/fetch.md`). Seul nodejs.org passait. Contournement dans `cbt` : `curl` remplit `tools/.downloads/<sha256>`, puis `codebase setup --frozen --offline`. Un poste derrière un proxy d'inspection rencontrera le même mur ; proto et mise l'ont franchi.
2. **Python refusé** : `CBK-0480` sure `python/share/terminfo/2/2621a` contre `2621A` (collision de casse, règle pour systèmes insensibles à la casse, appliquée aussi sous Linux). La variante `install_only_stripped` a les mêmes entrées.
3. **tar.gz multi-membres refusé** (CBK-0487) : c'est le cas de l'archive de mise. **tar.xz refusé** (CBK-0490, NB-0022) : proto ne publie que du xz sous Linux et macOS.
4. **`codebase exec` ne remonte pas à la racine** : il lit `codebase.toml` dans le répertoire courant (CBK-0100 depuis un sous-dossier) et lance la commande là. `cbt` rétablit le répertoire de l'appelant par `sh -c 'cd "$CBT_CWD" && exec "$@"'`.
5. **Pas de renommage du binaire** (déjà noté dans `registry/tools/README.md`) ; pas d'artefact Windows pour prettier.

proto :
6. Un `.prototools` avec plugins ou outil non intégré est ignoré tant que `proto trust` n'a pas été lancé (`cbt` le fait).
7. En environment d'agent, proto imprime du NDJSON ; `PROTO_REPORTER=text` le rétablit.
8. Les plugins officiels viennent d'un registre OCI (`ghcr.io`, 33 Mo en cache) : un hôte réseau de plus (non testé isolément).
9. `.protolock` n'a ni URL ni rust ; node y est enregistré avec le sha du `.tar.xz`.

mise :
10. Les fichiers parents fusionnent : un `mise.toml` à la racine fait fuiter ses outils (`bun 1.3.9 (missing)`) dans le dossier généré. proto remonte aussi, et lit `.nvmrc` comme source de version ; `proto -c local` l'évite (non intégré à `cbt`).
11. `mise install` à chaud réseau coupé échoue (exit 1 : il rafraîchit le lock pour 83 cibles, hôte `mise-versions.jdx.dev`) ; `--locked` règle le cas.
12. Binaire de 205 Mo ; le verrouillage de toutes les plateformes pèse sure le démarrage à froid.
13. `http:` sans table `platforms` écrit la même URL linux dans le lock pour toutes les plateformes (constaté, corrigé en générant `platforms.*`).

Communs : proto et mise installment Rust avec le profil par défaut (1 325 Mo contre 642 Mo en minimal + rustfmt + clippy).

## 6. Effort estimé pour un adaptateur de ce type

Dans ce spike : environ 80 lignes par adaptateur de provider, plus un noyau commun d'environ 350 lignes (modèle, catalogue, lock, shims, exec). Pour la production, estimations (non mesurées) :
- Modèle neutre, catalogue, `lock`, `verify`, `drift` : 1 à 2 semaines, dont la moitié en tests et plateformes Windows/macOS.
- Adaptateur proto : 3 à 4 jours (plugins TOML, `trust`, `-c local`, lecture de `.protolock`). Adaptateur mise : 3 à 4 jours (`http:` par plateforme, `--locked`, `MISE_CEILING_PATHS`, import de `mise.lock`).
- Étendre notre provider pour couvrir ce spike sans contournement :
  - CA personnalisée ou magasin système : 1 à 2 jours.
  - Renommage de binaire (`bins = [{ name, path }]`) : environ 1 jour.
  - tar.gz multi-membres : environ 1 jour.
  - tar.xz : 3 à 5 jours (décodeur en flux borné ; le risque est écrit dans la doc).
  - Python (règle ou exception sure la collision de casse, placeholder `{build}`) : 2 à 3 jours. L'astuce `version = "3.13.5+20250612"` passe la règle des versions (métadonnées de build) mais pas l'URL du tag.
  - Rust (type d'installateur « rustup » : rustup-init épinglé, `RUSTUP_HOME` et `CARGO_HOME` dans le store, `RUSTUP_TOOLCHAIN` dans `exec`, sha256 du manifeste du canal) : environ 1 semaine.
  - Source npm : 2 jours pour le tarball seul, advantage pour le graphe.

## 7. Verdict, et réponses aux points 5 à 8

**Réaliste sous conditions** : les trois providers (own, proto, mise) tiennent derrière `install` et `exec` pour les 7 outils (node, bun, uv, python, rust, prettier, oxfmt) à la bonne version. Conditions : le lock reste celui de Codebase (celui du provider n'est qu'un cache), l'archive et le build Python sont épinglés par Codebase, et les trous de notre provider (TLS, xz, Python, Rust, noms de binaires) sont comblés ou confiés à un provider voisin.

**5. Amorçage.** Proposition : un bloc `[provider]` du lock neutre (nom, version, URL, sha256 par plateforme) et la même primitive « télécharger, vérifier le sha256, stocker » que pour un outil ; `exec` met ensuite le provider dans son PATH. Mesuré (`out/bootstrap.txt`, une measure, via proxy) :
- mise via `codebase setup --offline` : la tar.gz est refusée (CBK-0487). Le binaire brut passe : 7,8 s de téléchargement (205,8 Mo), 154 ms de sha256, 0,25 s de stockage ; 197 Mo dans le store, plus 197 Mo de téléchargement gardé. Avec la tar.gz et un décodeur système : 2,9 s + 0,05 s + 1,3 s.
- proto : refusé (tar.xz, CBK-0490). Avec `tar xJf` système : 0,7 s + 12 ms + 0,9 s, 57 Mo. Le zip Windows est prévu (non essayé). Il faut le décodeur xz de NB-0022, ou un autre format publié par le vendeur (non vérifié : la release lue n'en propose pas).
- Aujourd'hui, mise en binaire brut est le seul amorçage qui marche avec la primitive telle quelle.

**6. Deux sources de vérité.** Constaté : un `.prototools` existent avec d'autres versions gagne depuis la racine (`bun 1.3.9`, non installé) ; la config générée gagne depuis son sous-dossier ; proto lit aussi `.nvmrc` ; mise fusionne les `mise.toml` parents mais ignore `.nvmrc` par défaut. Règle proposée : **générer et traiter comme cache.**
- La config du provider vit sous `.codebase/gen/<provider>/` (ignorée par git), isolée (`proto -c local`, `MISE_CEILING_PATHS`, config globale propre à Codebase).
- `codebase check` signale en erreur tout fichier natif à la racine (`.prototools`, `mise.toml`, `.tool-versions`, `.nvmrc`, `rust-toolchain.toml`) qui contredit `tools.toml` (`cbt drift`, `out/drift.txt`).
- Un import ponctuel (non écrit ici) sert à migrer un `.prototools` existent. Jamais deux écrivains.

**7. Outils npm.**
- Figés dans le lock de Codebase : un seul endroit pour toute la toolchain, pas de `node_modules`. Mais sûr seulement pour un paquet sans dépendances (prettier : 1 entrée) ; pour eslint (78 entrées), le sha256 du tarball ne fige rien d'utile.
- Laissés dans `package.json` : le gestionnaire de paquets verrouille le graphe (sha512) et l'outil suit le project. Mais deux endroits disent « prettier », et `exec` exige `node_modules` installé.
- Par provider : mise a un vrai backend npm avec lock par outil (testé : prettier ; eslint seulement installé, non verrouillé ici). proto n'a pas de backend npm, seulement un plugin TOML sure le tarball sans bit exécutable. own : manifeste sure le tarball, sans graphe.
- Recommendation : figer dans le lock les outils sans dépendances, laisser les autres à `package.json` (mise est alors le meilleur provider).

**8. Étendre notre provider, et comparison.** Pour étendre à Python et Rust : section 6.
- Mieux que proto et mise (observé) :
  - lock obligatoire avec URL, sha256, méthode (`verified`, `tofu` signalé) et hash du manifeste ;
  - sha256 contrôlé même hors ligne ;
  - archives hostiles refusées (c'est aussi ce qui bloque Python) et arbres en lecture seule ;
  - `exec --strict` et identité de toolchain pour les clés de cache ;
  - surcoût d'exec de 2,8 ms contre 43 à 73 ms, et 0,06 s à chaud ;
  - Rust léger quand on le pilote soi-même (642 Mo contre 1 325 Mo).
- Moins bien :
  - couverture : 4 manifests réels, ni Python ni Rust ;
  - TLS derrière un proxy d'inspection ;
  - formats d'archive (xz, tar.gz multi-membres) ;
  - pas de shims ni d'activation du shell, pas de renommage de binaire, pas de backend npm avec graphe, Windows particle pour prettier ;
  - toute la maintenance des manifests est à notre charge (proto et mise couvrent des centaines d'outils).

## Fichiers (dans `/home/user/codebase-spikes/10-tools/`)

`cbt/cbt.ts`, `proj/.codebase/tools.toml` et `tools.lock`, `out/samples-gen/` (`.prototools`, `.protolock`, `mise.toml`, `mise.lock`, `codebase.toml`, `codebase.lock`, manifests et plugins générés), `out/samples/mise-aube-lock.yaml`, `bench/install.sh`, `bench/exec.ts`, `bootstrap/` (manifests de l'essai d'amorçage), `out/*.txt` (measures, `tamper.txt`, `offline.txt`, `drift.txt`, `verify-*.txt`, `bootstrap.txt`, `versions.txt`).
