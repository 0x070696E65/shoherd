<p align="center"><img src="../../apps/desktop/app-icon.svg" width="120" alt=""></p>

<h1 align="center">ShoHerd</h1>

<p align="center">Seus agentes estão ocupados. Você sabe o que eles estão fazendo?</p>

<p align="center"><a href="https://shoherd.pages.dev/pt/"><b>shoherd.pages.dev</b></a></p>

<p align="center">
  <a href="https://github.com/hukusuke1007/shoherd/releases/latest"><img src="https://img.shields.io/github/v/release/hukusuke1007/shoherd?label=release" alt="latest release"></a>
  <a href="https://github.com/hukusuke1007/shoherd/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/hukusuke1007/shoherd/ci.yml?branch=main&label=CI" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="license: MIT"></a>
  <a href="#instalação"><img src="https://img.shields.io/badge/macOS-supported-blue" alt="macOS: supported"></a>
  <a href="#instalação"><img src="https://img.shields.io/badge/Linux-preview-blue" alt="Linux: preview"></a>
</p>

<p align="center">
  <a href="#ferramentas-compatíveis"><img src="https://img.shields.io/badge/Claude_Code-supported-blueviolet" alt="Claude Code: supported"></a>
  <a href="#ferramentas-compatíveis"><img src="https://img.shields.io/badge/Codex-supported-blueviolet" alt="Codex: supported"></a>
  <a href="#ferramentas-compatíveis"><img src="https://img.shields.io/badge/Antigravity-supported-blueviolet" alt="Antigravity: supported"></a>
  <a href="#ferramentas-compatíveis"><img src="https://img.shields.io/badge/Grok_Build-supported-blueviolet" alt="Grok Build: supported"></a>
  <a href="#ferramentas-compatíveis"><img src="https://img.shields.io/badge/OpenCode-supported-blueviolet" alt="OpenCode: supported"></a>
</p>

<p align="center">
  <a href="../../README.md">English</a> |
  <a href="README.ja.md">日本語</a> |
  <a href="README.zh-Hans.md">简体中文</a> |
  <a href="README.zh-Hant.md">繁體中文</a> |
  <a href="README.ko.md">한국어</a> |
  <a href="README.es.md">Español</a> |
  <a href="README.fr.md">Français</a> |
  <a href="README.it.md">Italiano</a> |
  Português
</p>

---

## O que é o ShoHerd?

**Coloque vários agentes para trabalhar ao mesmo tempo e logo você perde a conta de quem está fazendo o quê.**

Ele está avançando ou travou? O que ele leu e a que se conectou? De onde veio esta pasta?

O ShoHerd torna visível de novo o trabalho que você delega aos agentes.

- **Trabalho:** o que cada sessão está fazendo agora e qual delas precisa de você
- **Contexto:** o que foi carregado e para onde vão os tokens
- **Rede:** com o que ele se comunica e quantos dados troca
- **Conversas e memória:** o que ele registra e do que se lembra
- **Arquivos:** o que ele cria e quanto espaço ocupa

Funciona com Claude Code, Codex, Antigravity, Grok e OpenCode. Você não precisa mudar a forma como os usa, e o ShoHerd nunca envia suas conversas para lugar nenhum.

<p align="center"><img src="../images/sessions.pt.webp" alt="Lista de sessões do ShoHerd com estado, tempo decorrido e um aviso de conflito"></p>

É um app de desktop para macOS e Linux que fica na barra de menus, além de um comando `shoherd`. Tudo roda no seu computador. Não há conta nem telemetria.

**[Baixar para macOS](https://github.com/hukusuke1007/shoherd/releases/latest/download/ShoHerd.dmg)** (Apple Silicon). Para Linux e outras formas de instalar, veja [Instalação](#instalação).

## O que você pode fazer

### Encontrar a sessão que precisa de você

- Veja o estado de cada sessão, no que ela está trabalhando, o tempo decorrido, os tokens e o uso de CPU, GPU (macOS) e memória.
- Receba uma notificação quando uma sessão aguarda sua permissão ou resposta, fica sem resposta, é interrompida, deixa processos remanescentes ou altera a mesma worktree que outra sessão. As notificações de espera, as de conclusão e os sons podem ser ativados e desativados separadamente.
- Clique no título de uma sessão para ir até a ferramenta em que ela está rodando. Uma sessão de CLI que já terminou é retomada em um novo terminal.
- Encerre os processos de uma sessão travada.

### Ver o que está sendo enviado ao agente

![O contexto de uma sessão, dividido em definições das ferramentas, arquivos de instruções, mensagens e mais, com o tamanho de cada parte](../images/context.pt.webp)

Expanda uma sessão para ver o contexto atual: definições das ferramentas, prompt do sistema, arquivos de instruções, resumos e mensagens, com uma estimativa de quantos tokens cada parte ocupa. Você também pode abrir o texto completo no seu editor.

### Ver com quem ele se comunica

![O tráfego de rede de uma sessão, com host, finalidade, bytes enviados e recebidos e duração](../images/network.pt.webp)

A aba Rede lista as requisições a modelos, servidores MCP, sites e hosts acessados por comandos, com os bytes enviados e recebidos e a duração. Você pode exportar a lista para um arquivo de log.

### Recuperar espaço em disco

![O armazenamento usado pelos agentes, com as pastas que eles criaram da maior para a menor](../images/storage.pt.webp)

Os agentes deixam para trás `node_modules`, arquivos de build, worktrees e conversas antigas. O ShoHerd os encontra, mostra o tamanho e move para a Lixeira os que você escolher. Só as conversas do OpenCode, que não podem ir para a Lixeira, são excluídas permanentemente, uma por vez e após a sua confirmação. Para ver só o que uma sessão criou, expanda-a e abra a aba Armazenamento.

### Saber sem olhar

Enquanto um agente trabalha, a ovelha na barra de menus anda. Quanto mais CPU, GPU e memória as sessões usam, mais rápido ela vai. Você pode descrever um ícone ou um som de conclusão em palavras e pedir que o Claude Code, o Codex ou o Antigravity o crie.

O app e o comando `shoherd` estão disponíveis em português, inglês, francês, italiano, japonês, coreano, espanhol e chinês (simplificado e tradicional).

## Ferramentas compatíveis

| Ferramenta | Sessões, contexto e rede | Histórico | Memória dos agentes |
|---|---|---|---|
| Claude Code (CLI) | Sim | Sim | Sim |
| Codex (CLI e app ChatGPT) | Sim | Sim | Sim |
| Antigravity (CLI `agy` e app) | Sim | Sim | Ainda não |
| Grok Build (CLI) | Sim, sem as definições das ferramentas | Sim | Sim |
| OpenCode 2 (CLI) | Sim, sem o prompt do sistema e as definições das ferramentas | Sim | Sim |

As sessões iniciadas pelo T3 Code, cmux, Orca ou Herdr aparecem como sendo desse app, e clicar no título leva você até lá. As sessões iniciadas no app de desktop do Claude não aparecem, porque algumas rodam na nuvem e não deixam registro no seu computador.

## Instalação

### macOS

Você precisa de um Mac com Apple Silicon. Baixe o [ShoHerd.dmg](https://github.com/hukusuke1007/shoherd/releases/latest/download/ShoHerd.dmg), abra-o e arraste o ShoHerd para a pasta Aplicativos. O ShoHerd avisa quando há uma versão nova.

O ShoHerd encontra sozinho os dados das suas ferramentas, inclusive nos locais definidos com `CLAUDE_CONFIG_DIR` e `CODEX_HOME`. Você pode adicionar outros locais e contas em Ajustes.

### Instalar com um comando

```sh
curl -fsSL https://raw.githubusercontent.com/hukusuke1007/shoherd/main/install.sh | sh
```

No macOS, instala o app e o comando `shoherd`. No Linux (x64 e arm64), instala apenas o comando `shoherd`. Ele nunca pede sua senha. Execute-o de novo para atualizar. Se no macOS você quiser só o comando, termine a linha com `| sh -s -- --cli-only`.

### Compilar a partir do código-fonte

São necessários [Rust](https://rustup.rs) 1.92 ou mais recente, [Node.js](https://nodejs.org) 24 ou mais recente, [pnpm](https://pnpm.io) e os [pré-requisitos do Tauri](https://v2.tauri.app/start/prerequisites/) para o seu sistema.

```sh
git clone https://github.com/hukusuke1007/shoherd.git
cd shoherd
pnpm install
pnpm build --bundles app                               # macOS
cargo install --locked --path crates/shoherd-cli       # O comando shoherd
```

Depois, mova `target/release/bundle/macos/ShoHerd.app` para a pasta Aplicativos. Ainda não há um pacote do app para Linux, então por enquanto inicie-o com `pnpm dev`.

### Linha de comando

O comando `shoherd` mostra as mesmas sessões em um terminal.

```sh
shoherd watch           # Mostra as sessões continuamente (--once: uma única vez, --json: JSON)
shoherd status          # Mostra onde os dados de cada ferramenta foram encontrados
shoherd context --session-id <ID> --json  # Quantidades enviadas em uma sessão, sem o conteúdo
```

O `shoherd context` imprime em JSON as quantidades de tokens e os nomes das ferramentas, sem o conteúdo da conversa. O [CLI-CONTEXT.md](../../CLI-CONTEXT.md) (em inglês) descreve a saída, os erros e os limites.

## Privacidade

O ShoHerd apenas lê os dados das suas ferramentas. Ele só os altera quando você pede: ao mover algo para a Lixeira, ou ao excluir uma conversa do OpenCode, entrar ou sair pela CLI da própria ferramenta. As chaves de API e os tokens ficam ocultos na tela.

Suas conversas e seus ajustes não são enviados a nenhum servidor do ShoHerd, porque ele não existe. O ShoHerd se conecta à internet apenas nestes casos:

| Quando | Para onde | O que é enviado |
|---|---|---|
| Ao mostrar com quem uma sessão se comunica | O seu servidor DNS | Endereços IP e possíveis nomes de host |
| Ao procurar uma nova versão ao abrir e a cada hora, e ao baixá-la quando você decide atualizar | GitHub | Apenas a requisição do arquivo, nem mesmo a sua versão atual. Você pode desativar a verificação automática em Ajustes |
| Ao criar um ícone ou um som | A ferramenta que você escolher: Claude Code, Codex ou Antigravity | A descrição que você digita e, ao refinar um ícone, o rascunho atual |
| Ao entrar ou sair pelos Ajustes | A CLI da ferramenta se conecta ao serviço dela | O que essa CLI enviar |

O ShoHerd guarda os próprios ajustes em `~/Library/Application Support/app.product.shoherd` no macOS e em `~/.config/shoherd` no Linux.

## Limitações conhecidas

- As ferramentas não documentam como armazenam os dados, então uma atualização pode fazer parte do ShoHerd parar de funcionar até que ele seja adaptado.
- O OpenCode não registra quando pede a sua permissão. O ShoHerd mostra uma sessão como em espera quando um comando ou uma alteração de arquivo não começa após alguns segundos. Ele não consegue saber quando uma página web ou um servidor MCP precisa de permissão.
- O OpenCode executa todas as sessões em um único processo em segundo plano, então o ShoHerd não consegue encerrá-las uma a uma.
- Os bytes enviados e recebidos são medidos apenas no macOS e somente enquanto o ShoHerd está aberto.
- No Linux, todos os testes automatizados passam no Ubuntu 24.04, mas a bandeja, as notificações, os sons e a abertura de outros apps não foram testados em um desktop real.

## Como contribuir

Execute `pnpm install` e `pnpm dev` para iniciar o app a partir do código-fonte. O [CONTRIBUTING.md](../../CONTRIBUTING.md) (em inglês) explica as verificações a executar, a estrutura do repositório e os documentos de design.

## Licença

[MIT](../../LICENSE). As licenças das bibliotecas usadas estão listadas no app, em Ajustes > Sobre.

O ShoHerd é um projeto não oficial e não é afiliado à Anthropic, OpenAI, Google, xAI, OpenCode, T3 Tools, cmux, Herdr ou Orca, nem endossado por elas. Os nomes e logotipos dos produtos pertencem aos seus donos e não são cobertos pela licença MIT. No macOS, o app mostra os ícones das ferramentas instaladas no seu computador.

O nome vem de “herd”, “rebanho” em inglês: ele mantém o seu rebanho de agentes à vista.
