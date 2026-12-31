<p align="center"><img src="../../apps/desktop/app-icon.svg" width="120" alt=""></p>

<h1 align="center">ShoHerd</h1>

<p align="center">Vos agents sont occupés. Savez-vous ce qu’ils font ?</p>

<p align="center"><a href="https://shoherd.pages.dev/fr/"><b>shoherd.pages.dev</b></a></p>

<p align="center">
  <a href="https://github.com/hukusuke1007/shoherd/releases/latest"><img src="https://img.shields.io/github/v/release/hukusuke1007/shoherd?label=release" alt="latest release"></a>
  <a href="https://github.com/hukusuke1007/shoherd/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/hukusuke1007/shoherd/ci.yml?branch=main&label=CI" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="license: MIT"></a>
  <a href="#installation"><img src="https://img.shields.io/badge/macOS-supported-blue" alt="macOS: supported"></a>
  <a href="#installation"><img src="https://img.shields.io/badge/Linux-preview-blue" alt="Linux: preview"></a>
</p>

<p align="center">
  <a href="#outils-pris-en-charge"><img src="https://img.shields.io/badge/Claude_Code-supported-blueviolet" alt="Claude Code: supported"></a>
  <a href="#outils-pris-en-charge"><img src="https://img.shields.io/badge/Codex-supported-blueviolet" alt="Codex: supported"></a>
  <a href="#outils-pris-en-charge"><img src="https://img.shields.io/badge/Antigravity-supported-blueviolet" alt="Antigravity: supported"></a>
  <a href="#outils-pris-en-charge"><img src="https://img.shields.io/badge/Grok_Build-supported-blueviolet" alt="Grok Build: supported"></a>
  <a href="#outils-pris-en-charge"><img src="https://img.shields.io/badge/OpenCode-supported-blueviolet" alt="OpenCode: supported"></a>
</p>

<p align="center">
  <a href="../../README.md">English</a> |
  <a href="README.ja.md">日本語</a> |
  <a href="README.zh-Hans.md">简体中文</a> |
  <a href="README.zh-Hant.md">繁體中文</a> |
  <a href="README.ko.md">한국어</a> |
  <a href="README.es.md">Español</a> |
  Français |
  <a href="README.it.md">Italiano</a> |
  <a href="README.pt.md">Português</a>
</p>

---

## Qu’est-ce que ShoHerd ?

**Lancez plusieurs agents à la fois, et vous ne savez vite plus qui fait quoi.**

Est-ce qu’il avance, ou est-il bloqué ? Qu’a-t-il lu, et à quoi s’est-il connecté ? D’où vient ce dossier ?

ShoHerd rend de nouveau visible le travail que vous confiez aux agents.

- **Travail :** ce que fait chaque session en ce moment, et laquelle a besoin de vous
- **Contexte :** ce qu’il a chargé, et où passent les tokens
- **Réseau :** avec quoi il communique, et combien de données il échange
- **Conversations et mémoire :** ce qu’il enregistre, et ce qu’il retient
- **Fichiers :** ce qu’il crée, et l’espace que cela occupe

Compatible avec Claude Code, Codex, Antigravity, Grok et OpenCode. Vous n’avez rien à changer à vos habitudes, et ShoHerd n’envoie jamais vos conversations où que ce soit.

<p align="center"><img src="../images/sessions.fr.webp" alt="Liste des sessions dans ShoHerd, avec leur état, le temps écoulé et un avertissement de conflit"></p>

C’est une app de bureau pour macOS et Linux qui reste dans la barre des menus, accompagnée d’une commande `shoherd`. Tout s’exécute sur votre machine. Il n’y a ni compte ni télémétrie.

**[Télécharger pour macOS](https://github.com/hukusuke1007/shoherd/releases/latest/download/ShoHerd.dmg)** (puce Apple). Pour Linux et les autres méthodes, consultez [Installation](#installation).

## Ce que vous pouvez faire

### Trouver la session qui a besoin de vous

- Consultez l’état de chaque session, son travail en cours, le temps écoulé, les tokens et l’utilisation du CPU, du GPU (macOS) et de la mémoire.
- Recevez une notification quand une session attend votre autorisation ou votre réponse, ne répond pas, est interrompue, laisse des processus résiduels ou modifie le même worktree qu’une autre session. Les notifications d’attente, celles de fin et les sons peuvent être activés ou désactivés séparément.
- Cliquez sur le titre d’une session pour ouvrir l’outil dans lequel elle s’exécute. Une session CLI déjà terminée reprend dans un nouveau terminal.
- Arrêtez les processus d’une session bloquée.

### Voir ce qui est envoyé à l’agent

![Le contexte d’une session, réparti entre définitions des outils, fichiers d’instructions, messages, etc., avec la taille de chaque partie](../images/context.fr.webp)

Dépliez une session pour voir son contexte actuel : définitions des outils, prompt système, fichiers d’instructions, résumés et messages, avec une estimation du nombre de tokens de chaque partie. Vous pouvez aussi ouvrir le texte complet dans votre éditeur.

### Voir avec qui il communique

![Le trafic réseau d’une session, avec l’hôte, l’objet, les octets envoyés et reçus et la durée](../images/network.fr.webp)

L’onglet Réseau liste les requêtes vers les modèles, les serveurs MCP, les sites web et les hôtes contactés par les commandes, avec les octets envoyés et reçus et la durée. Vous pouvez exporter la liste dans un fichier journal.

### Récupérer de l’espace disque

![Le stockage utilisé par les agents, avec les dossiers qu’ils ont créés du plus grand au plus petit](../images/storage.fr.webp)

Les agents laissent derrière eux des `node_modules`, des fichiers de build, des worktrees et d’anciennes conversations. ShoHerd les trouve, affiche leur taille et place dans la corbeille ceux que vous choisissez. Seules les conversations OpenCode, qui ne peuvent pas aller dans la corbeille, sont supprimées définitivement, une par une et après votre confirmation. Pour voir uniquement ce qu’une session a créé, dépliez-la et ouvrez son onglet Stockage.

### Savoir sans regarder

Quand un agent travaille, le mouton de la barre des menus marche. Plus les sessions utilisent de CPU, de GPU et de mémoire, plus il va vite. Vous pouvez décrire une icône ou un son de fin avec des mots et demander à Claude Code, Codex ou Antigravity de les créer.

L’app et la commande `shoherd` sont disponibles en français, anglais, italien, japonais, coréen, portugais, espagnol et chinois (simplifié et traditionnel).

## Outils pris en charge

| Outil | Sessions, contexte et réseau | Historique | Mémoire des agents |
|---|---|---|---|
| Claude Code (CLI) | Oui | Oui | Oui |
| Codex (CLI et app ChatGPT) | Oui | Oui | Oui |
| Antigravity (CLI `agy` et app) | Oui | Oui | Pas encore |
| Grok Build (CLI) | Oui, sans les définitions des outils | Oui | Oui |
| OpenCode 2 (CLI) | Oui, sans le prompt système ni les définitions des outils | Oui | Oui |

Les sessions lancées depuis T3 Code, cmux, Orca ou Herdr sont affichées sous le nom de cette app, et un clic sur le titre vous y amène. Les sessions lancées dans l’app de bureau Claude ne sont pas affichées, car certaines s’exécutent dans le cloud et ne laissent aucune trace sur votre machine.

## Installation

### macOS

Il vous faut un Mac avec une puce Apple. Téléchargez [ShoHerd.dmg](https://github.com/hukusuke1007/shoherd/releases/latest/download/ShoHerd.dmg), ouvrez-le et faites glisser ShoHerd dans le dossier Applications. ShoHerd vous prévient quand une nouvelle version est disponible.

ShoHerd trouve tout seul les données de vos outils, y compris aux emplacements définis par `CLAUDE_CONFIG_DIR` et `CODEX_HOME`. Vous pouvez ajouter d’autres emplacements et comptes dans les Réglages.

### Installer avec une commande

```sh
curl -fsSL https://raw.githubusercontent.com/hukusuke1007/shoherd/main/install.sh | sh
```

Sous macOS, elle installe l’app et la commande `shoherd`. Sous Linux (x64 et arm64), elle n’installe que la commande `shoherd`. Elle ne demande jamais votre mot de passe. Relancez-la pour mettre à jour. Si vous ne voulez que la commande sous macOS, terminez la ligne par `| sh -s -- --cli-only`.

### Compiler depuis les sources

Il vous faut [Rust](https://rustup.rs) 1.92 ou plus récent, [Node.js](https://nodejs.org) 24 ou plus récent, [pnpm](https://pnpm.io) et les [prérequis de Tauri](https://v2.tauri.app/start/prerequisites/) pour votre système.

```sh
git clone https://github.com/hukusuke1007/shoherd.git
cd shoherd
pnpm install
pnpm build --bundles app                               # macOS
cargo install --locked --path crates/shoherd-cli       # La commande shoherd
```

Placez ensuite `target/release/bundle/macos/ShoHerd.app` dans le dossier Applications. Il n’y a pas encore de paquet de l’app pour Linux : lancez-la pour l’instant avec `pnpm dev`.

### Ligne de commande

La commande `shoherd` affiche les mêmes sessions dans un terminal.

```sh
shoherd watch           # Affiche les sessions en continu (--once : une seule fois, --json : JSON)
shoherd status          # Affiche où les données de chaque outil ont été trouvées
shoherd context --session-id <ID> --json  # Volumes envoyés dans une session, sans le contenu
```

`shoherd context` affiche en JSON les volumes de tokens et les noms des outils, sans le contenu de la conversation. [CLI-CONTEXT.md](../../CLI-CONTEXT.md) (en anglais) décrit la sortie, les erreurs et les limites.

## Confidentialité

ShoHerd se contente de lire les données de vos outils. Il ne les modifie que si vous le demandez : quand vous placez un élément dans la corbeille, ou quand vous supprimez une conversation OpenCode, vous connectez ou vous déconnectez avec la CLI de l’outil. Les clés d’API et les tokens sont masqués à l’écran.

Vos conversations et vos réglages ne sont envoyés à aucun serveur de ShoHerd, car il n’en existe pas. ShoHerd se connecte à l’extérieur uniquement dans les cas suivants :

| Quand | Où | Ce qui est envoyé |
|---|---|---|
| Pour afficher avec qui une session communique | Votre serveur DNS | Des adresses IP et des noms d’hôte possibles |
| Pour chercher une nouvelle version au lancement et toutes les heures, et la télécharger quand vous choisissez de mettre à jour | GitHub | Seulement la demande du fichier, pas même votre version actuelle. La vérification automatique se désactive dans les Réglages |
| Pour créer une icône ou un son | L’outil de votre choix : Claude Code, Codex ou Antigravity | La description que vous saisissez et, quand vous retouchez une icône, l’ébauche actuelle |
| Pour se connecter ou se déconnecter depuis les Réglages | La CLI de l’outil se connecte à son service | Ce que cette CLI envoie |

ShoHerd conserve ses propres réglages dans `~/Library/Application Support/app.product.shoherd` sous macOS et dans `~/.config/shoherd` sous Linux.

## Limites connues

- Les outils ne documentent pas la façon dont ils stockent leurs données. Une mise à jour peut donc empêcher une partie de ShoHerd de fonctionner jusqu’à ce qu’il soit adapté.
- OpenCode n’enregistre pas ses demandes d’autorisation. ShoHerd affiche une session en attente quand une commande ou une modification de fichier n’a pas commencé après quelques secondes. Il ne peut pas savoir quand une page web ou un serveur MCP attend une autorisation.
- OpenCode exécute toutes ses sessions dans un seul processus en arrière-plan : ShoHerd ne peut donc pas les arrêter une par une.
- Les octets envoyés et reçus ne sont mesurés que sous macOS, et seulement quand ShoHerd est ouvert.
- Sous Linux, tous les tests automatiques réussissent sur Ubuntu 24.04, mais la zone de notification, les notifications, les sons et l’ouverture d’autres apps n’ont pas été essayés sur un vrai bureau.

## Contribuer

Exécutez `pnpm install` puis `pnpm dev` pour lancer l’app depuis les sources. [CONTRIBUTING.md](../../CONTRIBUTING.md) (en anglais) présente les vérifications à lancer, l’organisation du dépôt et les documents de conception.

## Licence

[MIT](../../LICENSE). Les licences des bibliothèques utilisées sont affichées dans l’app, dans Réglages > À propos.

ShoHerd est un projet non officiel. Il n’est ni affilié à Anthropic, OpenAI, Google, xAI, OpenCode, T3 Tools, cmux, Herdr ou Orca, ni approuvé par eux. Les noms et logos des produits appartiennent à leurs propriétaires et ne sont pas couverts par la licence MIT. Sous macOS, l’app affiche les icônes des outils installés sur votre ordinateur.

Le nom vient de l’anglais « herd », « troupeau » : il garde votre troupeau d’agents à l’œil.
