<p align="center"><img src="../../apps/desktop/app-icon.svg" width="120" alt=""></p>

<h1 align="center">ShoHerd</h1>

<p align="center">Tus agentes están ocupados. ¿Sabes qué están haciendo?</p>

<p align="center"><a href="https://shoherd.pages.dev/es/"><b>shoherd.pages.dev</b></a></p>

<p align="center">
  <a href="https://github.com/hukusuke1007/shoherd/releases/latest"><img src="https://img.shields.io/github/v/release/hukusuke1007/shoherd?label=release" alt="latest release"></a>
  <a href="https://github.com/hukusuke1007/shoherd/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/hukusuke1007/shoherd/ci.yml?branch=main&label=CI" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="license: MIT"></a>
  <a href="#instalación"><img src="https://img.shields.io/badge/macOS-supported-blue" alt="macOS: supported"></a>
  <a href="#instalación"><img src="https://img.shields.io/badge/Linux-preview-blue" alt="Linux: preview"></a>
</p>

<p align="center">
  <a href="#herramientas-compatibles"><img src="https://img.shields.io/badge/Claude_Code-supported-blueviolet" alt="Claude Code: supported"></a>
  <a href="#herramientas-compatibles"><img src="https://img.shields.io/badge/Codex-supported-blueviolet" alt="Codex: supported"></a>
  <a href="#herramientas-compatibles"><img src="https://img.shields.io/badge/Antigravity-supported-blueviolet" alt="Antigravity: supported"></a>
  <a href="#herramientas-compatibles"><img src="https://img.shields.io/badge/Grok_Build-supported-blueviolet" alt="Grok Build: supported"></a>
  <a href="#herramientas-compatibles"><img src="https://img.shields.io/badge/OpenCode-supported-blueviolet" alt="OpenCode: supported"></a>
</p>

<p align="center">
  <a href="../../README.md">English</a> |
  <a href="README.ja.md">日本語</a> |
  <a href="README.zh-Hans.md">简体中文</a> |
  <a href="README.zh-Hant.md">繁體中文</a> |
  <a href="README.ko.md">한국어</a> |
  Español |
  <a href="README.fr.md">Français</a> |
  <a href="README.it.md">Italiano</a> |
  <a href="README.pt.md">Português</a>
</p>

---

## ¿Qué es ShoHerd?

**Pon a trabajar a varios agentes a la vez y enseguida perderás la cuenta de quién hace qué.**

¿Está avanzando o se ha quedado atascado? ¿Qué ha leído y a qué se ha conectado? ¿De dónde ha salido esta carpeta?

ShoHerd vuelve a hacer visible el trabajo que delegas en los agentes.

- **Trabajo:** qué está haciendo cada sesión ahora mismo y cuál te necesita
- **Contexto:** qué ha cargado y en qué se van los tokens
- **Red:** con qué se comunica y cuántos datos intercambia
- **Conversaciones y memoria:** qué registra y qué recuerda
- **Archivos:** qué crea y cuánto espacio ocupa

Funciona con Claude Code, Codex, Antigravity, Grok y OpenCode. No tienes que cambiar tu forma de usarlos, y ShoHerd nunca envía tus conversaciones a ningún sitio.

<p align="center"><img src="../images/sessions.es.webp" alt="Lista de sesiones de ShoHerd con su estado, el tiempo transcurrido y un aviso de conflicto"></p>

Es una app de escritorio para macOS y Linux que permanece en la barra de menús, y también incluye el comando `shoherd`. Todo se ejecuta en tu equipo. No necesitas una cuenta y no hay telemetría.

**[Descargar para macOS](https://github.com/hukusuke1007/shoherd/releases/latest/download/ShoHerd.dmg)** (Apple Silicon). Para Linux y otras formas de instalarlo, consulta [Instalación](#instalación).

## Qué puedes hacer

### Encontrar la sesión que te necesita

- Consulta el estado de cada sesión, en qué está trabajando, el tiempo transcurrido, los tokens y el uso de CPU, GPU (macOS) y memoria.
- Recibe un aviso cuando una sesión espera tu permiso o tu respuesta, no responde, se interrumpe, deja procesos residuales o modifica el mismo worktree que otra sesión. Los avisos de espera, los de finalización y los sonidos se pueden activar y desactivar por separado.
- Haz clic en el título de una sesión para ir a la herramienta donde se ejecuta. Una sesión de CLI que ya terminó se reanuda en un terminal nuevo.
- Finaliza los procesos de una sesión atascada.

### Ver qué se le envía al agente

![El contexto de una sesión, dividido en definiciones de herramientas, archivos de instrucciones, mensajes y más, con el tamaño de cada parte](../images/context.es.webp)

Despliega una sesión para ver su contexto actual: las definiciones de herramientas, el prompt del sistema, los archivos de instrucciones, los resúmenes y los mensajes, con una estimación de los tokens que ocupa cada parte. También puedes abrir el texto completo en tu editor.

### Ver con quién se comunica

![El tráfico de red de una sesión, con el host, el propósito, los bytes enviados y recibidos y la duración](../images/network.es.webp)

La pestaña Red muestra las solicitudes a modelos, servidores MCP, sitios web y hosts a los que acceden los comandos, con los bytes enviados y recibidos y la duración. Puedes exportar la lista a un archivo de registro.

### Recuperar espacio en disco

![El almacenamiento que usan los agentes, con las carpetas que crearon ordenadas de mayor a menor](../images/storage.es.webp)

Los agentes dejan atrás `node_modules`, resultados de compilación, worktrees y conversaciones antiguas. ShoHerd los encuentra, muestra su tamaño y mueve a la papelera los que elijas. Solo las conversaciones de OpenCode, que no pueden ir a la papelera, se eliminan de forma permanente, una a una y tras tu confirmación. Para ver solo lo que creó una sesión, despliégala y abre su pestaña Almacenamiento.

### Saberlo sin mirar

Mientras un agente trabaja, la oveja de la barra de menús camina. Cuanta más CPU, GPU y memoria usan las sesiones, más rápido va. Puedes describir con palabras un icono o un sonido de finalización y pedir a Claude Code, Codex o Antigravity que lo cree.

La app y el comando `shoherd` están disponibles en español, inglés, francés, italiano, japonés, coreano, portugués y chino (simplificado y tradicional).

## Herramientas compatibles

| Herramienta | Sesiones, contexto y red | Historial | Memoria de agentes |
|---|---|---|---|
| Claude Code (CLI) | Sí | Sí | Sí |
| Codex (CLI y la app ChatGPT) | Sí | Sí | Sí |
| Antigravity (CLI `agy` y app) | Sí | Sí | Aún no |
| Grok Build (CLI) | Sí, sin definiciones de herramientas | Sí | Sí |
| OpenCode 2 (CLI) | Sí, sin el prompt del sistema ni las definiciones de herramientas | Sí | Sí |

Las sesiones iniciadas desde T3 Code, cmux, Orca o Herdr aparecen bajo esa app, y al hacer clic en el título se abre allí. Las sesiones iniciadas en la app de escritorio de Claude no aparecen, porque algunas se ejecutan en la nube y no dejan ningún registro en tu equipo.

## Instalación

### macOS

Necesitas un Mac con Apple Silicon. Descarga [ShoHerd.dmg](https://github.com/hukusuke1007/shoherd/releases/latest/download/ShoHerd.dmg), ábrelo y arrastra ShoHerd a la carpeta Aplicaciones. ShoHerd te avisa cuando hay una versión nueva.

ShoHerd encuentra por sí solo los datos de tus herramientas, incluidas las ubicaciones definidas con `CLAUDE_CONFIG_DIR` y `CODEX_HOME`. Puedes añadir otras ubicaciones y cuentas en Ajustes.

### Instalar con un comando

```sh
curl -fsSL https://raw.githubusercontent.com/hukusuke1007/shoherd/main/install.sh | sh
```

En macOS instala la app y el comando `shoherd`. En Linux (x64 y arm64) instala solo el comando `shoherd`. Nunca pide tu contraseña. Ejecútalo de nuevo para actualizar. Si en macOS solo quieres el comando, termina la línea con `| sh -s -- --cli-only`.

### Compilar desde el código fuente

Necesitas [Rust](https://rustup.rs) 1.92 o posterior, [Node.js](https://nodejs.org) 24 o posterior, [pnpm](https://pnpm.io) y los [requisitos previos de Tauri](https://v2.tauri.app/start/prerequisites/) para tu sistema.

```sh
git clone https://github.com/hukusuke1007/shoherd.git
cd shoherd
pnpm install
pnpm build --bundles app                               # macOS
cargo install --locked --path crates/shoherd-cli       # El comando shoherd
```

Después, mueve `target/release/bundle/macos/ShoHerd.app` a la carpeta Aplicaciones. Todavía no hay un paquete de la app para Linux, así que por ahora iníciala con `pnpm dev`.

### Línea de comandos

El comando `shoherd` muestra las mismas sesiones en un terminal.

```sh
shoherd watch           # Muestra las sesiones continuamente (--once: una sola vez, --json: JSON)
shoherd status          # Muestra dónde se encontraron los datos de cada herramienta
shoherd context --session-id <ID> --json  # Cantidades enviadas en una sesión, sin el contenido
```

`shoherd context` imprime en JSON las cantidades de tokens y los nombres de las herramientas, sin el contenido de la conversación. [CLI-CONTEXT.md](../../CLI-CONTEXT.md) (en inglés) describe la salida, los errores y los límites.

## Privacidad

ShoHerd solo lee los datos de tus herramientas. Los cambia únicamente cuando tú lo pides: al mover algo a la papelera, o al eliminar una conversación de OpenCode, iniciar sesión o cerrarla mediante la CLI de la propia herramienta. Las claves de API y los tokens se ocultan en pantalla.

Tus conversaciones y ajustes no se envían a ningún servidor de ShoHerd, porque no existe ninguno. ShoHerd se conecta al exterior solo en estos casos:

| Cuándo | A dónde | Qué se envía |
|---|---|---|
| Al mostrar con quién se comunica una sesión | Tu servidor DNS | Direcciones IP y posibles nombres de host |
| Al buscar una versión nueva al iniciar y cada hora, y al descargarla cuando decides actualizar | GitHub | Solo la solicitud del archivo, ni siquiera tu versión actual. Puedes desactivar la comprobación automática en Ajustes |
| Al crear un icono o un sonido | La herramienta que elijas: Claude Code, Codex o Antigravity | La descripción que escribes y, al retocar un icono, el borrador actual |
| Al iniciar o cerrar sesión desde Ajustes | La CLI de la herramienta se conecta a su servicio | Lo que envíe esa CLI |

ShoHerd guarda sus propios ajustes en `~/Library/Application Support/app.product.shoherd` en macOS y en `~/.config/shoherd` en Linux.

## Limitaciones conocidas

- Las herramientas no documentan cómo guardan sus datos, así que una actualización puede hacer que una parte de ShoHerd deje de funcionar hasta que se adapte.
- OpenCode no registra cuándo pide tu permiso. ShoHerd muestra una sesión como en espera cuando un comando o un cambio de archivo no ha empezado tras unos segundos. No puede saber cuándo una página web o un servidor MCP necesita permiso.
- OpenCode ejecuta todas sus sesiones en un solo proceso en segundo plano, así que ShoHerd no puede terminarlas una por una.
- Los bytes enviados y recibidos se miden solo en macOS y solo mientras ShoHerd está abierto.
- En Linux, todas las pruebas automáticas pasan en Ubuntu 24.04, pero la bandeja, los avisos, los sonidos y la apertura de otras apps no se han probado en un escritorio real.

## Contribuir

Ejecuta `pnpm install` y `pnpm dev` para iniciar la app desde el código fuente. [CONTRIBUTING.md](../../CONTRIBUTING.md) (en inglés) explica las comprobaciones que hay que ejecutar, la estructura del repositorio y los documentos de diseño.

## Licencia

[MIT](../../LICENSE). Las licencias de las bibliotecas que usa se pueden consultar en la app, en Ajustes > Acerca de.

ShoHerd es un proyecto no oficial y no está afiliado a Anthropic, OpenAI, Google, xAI, OpenCode, T3 Tools, cmux, Herdr ni Orca, ni cuenta con su respaldo. Los nombres y logotipos de los productos pertenecen a sus propietarios y no están cubiertos por la licencia MIT. En macOS, la app muestra los iconos de las herramientas instaladas en tu equipo.

El nombre viene de «herd», «rebaño» en inglés: mantiene a la vista tu rebaño de agentes.
