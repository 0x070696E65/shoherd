<p align="center"><img src="../../apps/desktop/app-icon.svg" width="120" alt=""></p>

<h1 align="center">ShoHerd</h1>

<p align="center">I tuoi agenti sono al lavoro. Sai cosa stanno facendo?</p>

<p align="center"><a href="https://shoherd.pages.dev/it/"><b>shoherd.pages.dev</b></a></p>

<p align="center">
  <a href="https://github.com/hukusuke1007/shoherd/releases/latest"><img src="https://img.shields.io/github/v/release/hukusuke1007/shoherd?label=release" alt="latest release"></a>
  <a href="https://github.com/hukusuke1007/shoherd/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/hukusuke1007/shoherd/ci.yml?branch=main&label=CI" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="license: MIT"></a>
  <a href="#installazione"><img src="https://img.shields.io/badge/macOS-supported-blue" alt="macOS: supported"></a>
  <a href="#installazione"><img src="https://img.shields.io/badge/Linux-preview-blue" alt="Linux: preview"></a>
</p>

<p align="center">
  <a href="#strumenti-supportati"><img src="https://img.shields.io/badge/Claude_Code-supported-blueviolet" alt="Claude Code: supported"></a>
  <a href="#strumenti-supportati"><img src="https://img.shields.io/badge/Codex-supported-blueviolet" alt="Codex: supported"></a>
  <a href="#strumenti-supportati"><img src="https://img.shields.io/badge/Antigravity-supported-blueviolet" alt="Antigravity: supported"></a>
  <a href="#strumenti-supportati"><img src="https://img.shields.io/badge/Grok_Build-supported-blueviolet" alt="Grok Build: supported"></a>
  <a href="#strumenti-supportati"><img src="https://img.shields.io/badge/OpenCode-supported-blueviolet" alt="OpenCode: supported"></a>
</p>

<p align="center">
  <a href="../../README.md">English</a> |
  <a href="README.ja.md">日本語</a> |
  <a href="README.zh-Hans.md">简体中文</a> |
  <a href="README.zh-Hant.md">繁體中文</a> |
  <a href="README.ko.md">한국어</a> |
  <a href="README.es.md">Español</a> |
  <a href="README.fr.md">Français</a> |
  Italiano |
  <a href="README.pt.md">Português</a>
</p>

---

## Che cos’è ShoHerd?

**Fai lavorare più agenti insieme e in poco tempo non sai più chi sta facendo cosa.**

Sta andando avanti o si è bloccato? Che cosa ha letto, e a che cosa si è collegato? Da dove arriva questa cartella?

ShoHerd rende di nuovo visibile il lavoro che affidi agli agenti.

- **Lavoro:** che cosa sta facendo ogni sessione in questo momento, e quale ha bisogno di te
- **Contesto:** che cosa ha caricato, e dove finiscono i token
- **Rete:** con chi comunica, e quanti dati scambia
- **Conversazioni e memoria:** che cosa registra, e che cosa ricorda
- **File:** che cosa crea, e quanto spazio occupa

Funziona con Claude Code, Codex, Antigravity, Grok e OpenCode. Non devi cambiare il modo in cui li usi, e ShoHerd non invia mai le tue conversazioni da nessuna parte.

<p align="center"><img src="../images/sessions.it.webp" alt="Elenco delle sessioni in ShoHerd con stato, tempo trascorso e un avviso di conflitto"></p>

È un’app desktop per macOS e Linux che resta nella barra dei menu, con in più il comando `shoherd`. Tutto viene eseguito sul tuo computer. Non servono account e non c’è telemetria.

**[Scarica per macOS](https://github.com/hukusuke1007/shoherd/releases/latest/download/ShoHerd.dmg)** (Apple Silicon). Per Linux e per gli altri metodi, vedi [Installazione](#installazione).

## Cosa puoi fare

### Trovare la sessione che ha bisogno di te

- Controlla lo stato di ogni sessione, a cosa sta lavorando, il tempo trascorso, i token e l’uso di CPU, GPU (macOS) e memoria.
- Ricevi una notifica quando una sessione attende la tua autorizzazione o una risposta, non risponde, viene interrotta, lascia processi residui o modifica lo stesso worktree di un’altra sessione. Le notifiche di attesa, quelle di completamento e i suoni si possono attivare e disattivare separatamente.
- Fai clic sul titolo di una sessione per passare allo strumento in cui è in esecuzione. Una sessione CLI già terminata riprende in un nuovo terminale.
- Termina i processi di una sessione bloccata.

### Vedere cosa viene inviato all’agente

![Il contesto di una sessione, diviso in definizioni degli strumenti, file di istruzioni, messaggi e altro, con la dimensione di ogni parte](../images/context.it.webp)

Espandi una sessione per vedere il contesto attuale: definizioni degli strumenti, prompt di sistema, file di istruzioni, riepiloghi e messaggi, con una stima dei token di ogni parte. Puoi anche aprire il testo completo nel tuo editor.

### Vedere con chi comunica

![Il traffico di rete di una sessione, con host, scopo, byte inviati e ricevuti e durata](../images/network.it.webp)

La scheda Rete elenca le richieste a modelli, server MCP, siti web e host raggiunti dai comandi, con i byte inviati e ricevuti e la durata. Puoi esportare l’elenco in un file di log.

### Recuperare spazio su disco

![Lo spazio usato dagli agenti, con le cartelle che hanno creato dalla più grande alla più piccola](../images/storage.it.webp)

Gli agenti lasciano dietro di sé `node_modules`, file di build, worktree e vecchie conversazioni. ShoHerd li trova, ne mostra la dimensione e sposta nel Cestino quelli che scegli. Solo le conversazioni di OpenCode, che non possono finire nel Cestino, vengono eliminate definitivamente, una alla volta e dopo la tua conferma. Per vedere solo ciò che ha creato una sessione, espandila e apri la scheda Spazio.

### Saperlo senza guardare

Mentre un agente lavora, la pecora nella barra dei menu cammina. Più CPU, GPU e memoria usano le sessioni, più va veloce. Puoi descrivere a parole un’icona o un suono di completamento e farli creare a Claude Code, Codex o Antigravity.

L’app e il comando `shoherd` sono disponibili in italiano, inglese, francese, giapponese, coreano, portoghese, spagnolo e cinese (semplificato e tradizionale).

## Strumenti supportati

| Strumento | Sessioni, contesto e rete | Cronologia | Memoria agenti |
|---|---|---|---|
| Claude Code (CLI) | Sì | Sì | Sì |
| Codex (CLI e app ChatGPT) | Sì | Sì | Sì |
| Antigravity (CLI `agy` e app) | Sì | Sì | Non ancora |
| Grok Build (CLI) | Sì, senza definizioni degli strumenti | Sì | Sì |
| OpenCode 2 (CLI) | Sì, senza il prompt di sistema e le definizioni degli strumenti | Sì | Sì |

Le sessioni avviate da T3 Code, cmux, Orca o Herdr sono elencate sotto quell’app, e un clic sul titolo ti porta lì. Le sessioni avviate nell’app desktop di Claude non sono elencate, perché alcune vengono eseguite nel cloud e non lasciano traccia sul tuo computer.

## Installazione

### macOS

Ti serve un Mac con Apple Silicon. Scarica [ShoHerd.dmg](https://github.com/hukusuke1007/shoherd/releases/latest/download/ShoHerd.dmg), aprilo e trascina ShoHerd nella cartella Applicazioni. ShoHerd ti avvisa quando c’è una nuova versione.

ShoHerd trova da solo i dati dei tuoi strumenti, comprese le posizioni impostate con `CLAUDE_CONFIG_DIR` e `CODEX_HOME`. Puoi aggiungere altre posizioni e altri account nelle Impostazioni.

### Installare con un comando

```sh
curl -fsSL https://raw.githubusercontent.com/hukusuke1007/shoherd/main/install.sh | sh
```

Su macOS installa l’app e il comando `shoherd`. Su Linux (x64 e arm64) installa solo il comando `shoherd`. Non chiede mai la password. Eseguilo di nuovo per aggiornare. Se su macOS vuoi solo il comando, termina la riga con `| sh -s -- --cli-only`.

### Compilare dal codice sorgente

Ti servono [Rust](https://rustup.rs) 1.92 o successivo, [Node.js](https://nodejs.org) 24 o successivo, [pnpm](https://pnpm.io) e i [prerequisiti di Tauri](https://v2.tauri.app/start/prerequisites/) per il tuo sistema.

```sh
git clone https://github.com/hukusuke1007/shoherd.git
cd shoherd
pnpm install
pnpm build --bundles app                               # macOS
cargo install --locked --path crates/shoherd-cli       # Il comando shoherd
```

Poi sposta `target/release/bundle/macos/ShoHerd.app` nella cartella Applicazioni. Non c’è ancora un pacchetto dell’app per Linux, quindi per ora avviala con `pnpm dev`.

### Riga di comando

Il comando `shoherd` mostra le stesse sessioni in un terminale.

```sh
shoherd watch           # Mostra le sessioni di continuo (--once: una sola volta, --json: JSON)
shoherd status          # Mostra dove sono stati trovati i dati di ogni strumento
shoherd context --session-id <ID> --json  # Quantità inviate in una sessione, senza il contenuto
```

`shoherd context` stampa in JSON le quantità di token e i nomi degli strumenti, senza il contenuto della conversazione. [CLI-CONTEXT.md](../../CLI-CONTEXT.md) (in inglese) descrive l’output, gli errori e i limiti.

## Privacy

ShoHerd si limita a leggere i dati dei tuoi strumenti. Li modifica solo quando lo chiedi tu: spostando qualcosa nel Cestino, oppure eliminando una conversazione di OpenCode, accedendo o uscendo tramite la CLI dello strumento. Le chiavi API e i token sono nascosti sullo schermo.

Le tue conversazioni e le tue impostazioni non vengono inviate a nessun server di ShoHerd, perché non ne esistono. ShoHerd si connette all’esterno solo in questi casi:

| Quando | Dove | Cosa viene inviato |
|---|---|---|
| Per mostrare con chi comunica una sessione | Il tuo server DNS | Indirizzi IP e possibili nomi host |
| Per cercare una nuova versione all’avvio e ogni ora, e per scaricarla quando scegli di aggiornare | GitHub | Solo la richiesta del file, nemmeno la tua versione attuale. Puoi disattivare il controllo automatico nelle Impostazioni |
| Per creare un’icona o un suono | Lo strumento che scegli: Claude Code, Codex o Antigravity | La descrizione che scrivi e, quando ritocchi un’icona, la bozza attuale |
| Per accedere o uscire dalle Impostazioni | La CLI dello strumento si connette al suo servizio | Ciò che invia quella CLI |

ShoHerd conserva le proprie impostazioni in `~/Library/Application Support/app.product.shoherd` su macOS e in `~/.config/shoherd` su Linux.

## Limiti noti

- Gli strumenti non documentano come salvano i dati, quindi un loro aggiornamento può impedire a una parte di ShoHerd di funzionare finché ShoHerd non viene adeguato.
- OpenCode non registra quando chiede il tuo permesso. ShoHerd mostra una sessione in attesa quando un comando o una modifica a un file non è iniziata dopo qualche secondo. Non può sapere quando una pagina web o un server MCP richiede il permesso.
- OpenCode esegue tutte le sessioni in un unico processo in background, quindi ShoHerd non può terminarle una alla volta.
- I byte inviati e ricevuti sono misurati solo su macOS e solo mentre ShoHerd è aperto.
- Su Linux tutti i test automatici passano su Ubuntu 24.04, ma l’area di notifica, le notifiche, i suoni e l’apertura di altre app non sono stati provati su un desktop reale.

## Contribuire

Esegui `pnpm install` e `pnpm dev` per avviare l’app dal codice sorgente. [CONTRIBUTING.md](../../CONTRIBUTING.md) (in inglese) descrive i controlli da eseguire, la struttura del repository e i documenti di progettazione.

## Licenza

[MIT](../../LICENSE). Le licenze delle librerie usate sono elencate nell’app, in Impostazioni > Informazioni.

ShoHerd è un progetto non ufficiale e non è affiliato ad Anthropic, OpenAI, Google, xAI, OpenCode, T3 Tools, cmux, Herdr o Orca, né approvato da loro. I nomi e i loghi dei prodotti appartengono ai rispettivi proprietari e non sono coperti dalla licenza MIT. Su macOS l’app mostra le icone degli strumenti installati sul tuo computer.

Il nome viene da “herd”, “gregge” in inglese: tiene d’occhio il tuo gregge di agenti.
