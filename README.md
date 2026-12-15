# `rustrss`

[![Rust 2021](https://img.shields.io/badge/Rust-2021-orange?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Pure Rust](https://img.shields.io/badge/TLS-rustls%20(Pure%20Rust)-blue)](https://github.com/rustls/rustls)
[![Tokio](https://img.shields.io/badge/Async-Tokio-000000?logo=rust)](https://tokio.rs/)
[![Ratatui](https://img.shields.io/badge/TUI-Ratatui-2ea44f)](https://ratatui.rs/)
[![GitHub last commit](https://img.shields.io/github/last-commit/boleklolek/rustrss)](https://github.com/boleklolek/rustrss)

Lector y demonio RSS / Atom / JSON Feed minimalista en **Rust puro** (cero dependencias C/C++, TLS sobre `rustls`), con interfaz TUI de 3 paneles, árbol de temas, edición de feeds en vivo y sincronización en streaming.

---

## Características principales

- **100% Pure Rust:** Sin enlaces FFI ni dependencias del sistema (`openssl-sys`, `sqlite`, etc.).
- **Descarga concurrente en streaming:** Hasta **20 conexiones simultáneas** (`tokio::sync::Semaphore`) con `JoinSet` y `mpsc` para mostrar las noticias en cuanto responde cada feed, sin esperar a los servidores lentos (timeouts de `3s` conexión / `6s` total).
- **Caché HTTP:** Respeta cabeceras `ETag` e `If-Modified-Since` (`304 Not Modified`) para ahorrar ancho de banda.
- **Tree Manager lateral:** Agrupa tus feeds por temas/categorías desde [feeds.txt](feeds.txt) y filtra artículos por tema o feed individual.
- **Edición en vivo:** Agrega, edita o elimina feeds directamente desde la TUI sin reiniciar el demonio.
- **Persistencia atómica:** Deduplica artículos en `seen_ids.txt` con rotación FIFO de hasta **10,000 registros** y escritura atómica (`seen_ids.tmp` + `rename`), manteniendo hasta **2,000 artículos** en RAM.

---

## Instalación y compilación

```bash
git clone git@github.com:boleklolek/rustrss.git
cd rustrss
cargo build --release
```

El binario optimizado se genera en `./target/release/rss_daemon` (también puedes ejecutarlo directamente con `cargo run --release`).

---

## Configurar tus feeds y temas (`feeds.txt`)

Edita [feeds.txt](feeds.txt) colocando **una URL por línea** (soporta RSS 2.0, Atom y JSON Feed). Los encabezados con `#` funcionan como **temas/categorías** en el árbol lateral izquierdo (las URLs sin encabezado se agrupan en `General`):

```text
# Rust
https://blog.rust-lang.org/feed.xml
https://this-week-in-rust.org/rss.xml

# Tech & News
https://hnrss.org/frontpage
```

> [!TIP]
> **Gestión 100% en vivo desde la TUI:** **También puedes agregar, editar y eliminar feeds directamente dentro de la interfaz TUI sin necesidad de editar el archivo manualmente ni reiniciar.** Usa `a` para agregar en 2 pasos (1: URL, 2: tema/categoría para el árbol, creando `# Tema` automáticamente si es nuevo) o `f` para abrir el gestor completo de `feeds.txt`.

---

## Modos de ejecución y filtrado

### 1. Modo TUI interactivo (por defecto, o `--tui`)
```bash
./target/release/rss_daemon
```

### 2. Modo GUI Web local (`--gui` / `-g` y `--port`)
Levanta una interfaz web local (HTML + CSS + JS embebidos en el binario, sin Node.js ni dependencias C/C++) en `http://127.0.0.1:7878` y abre automáticamente tu navegador:

```bash
./target/release/rss_daemon --gui
./target/release/rss_daemon --gui --port 8080
```

### 2. Pre-filtrado por palabras clave (`--filter` / `-f`)
Descarga todos los feeds, pero solo guarda y muestra artículos cuyo título o resumen contenga al menos una de las palabras indicadas (sin distinguir mayúsculas/minúsculas):

```bash
./target/release/rss_daemon --filter rust linux seguridad
```

### 3. Modo consola continuo (`--headless` / `-c`)
Imprime los artículos nuevos conforme llegan en streaming a la salida estándar (ciclo cada **300 segundos**):

```bash
./target/release/rss_daemon --headless
./target/release/rss_daemon --headless --filter rust linux
```

### 4. Rutas personalizadas (`--feeds` y `--state`)
Por defecto usa `feeds.txt` y `seen_ids.txt` en el directorio actual. Puedes especificar rutas personalizadas:

```bash
./target/release/rss_daemon --feeds ~/.config/rustrss/feeds.txt --state ~/.local/state/rustrss/seen_ids.txt
```

### 5. Versión y actualizaciones vía Git (`--version`, `--check-update`, `--update`)
Puedes ver la versión actual (tag + hash de Git), comprobar si hay nuevos commits/tags en `origin/main` y actualizar + recompilar automáticamente (preservando tus cambios locales en `feeds.txt`):

```bash
./target/release/rss_daemon --version        # o -V
./target/release/rss_daemon --check-update   # solo verifica si hay cambios
./target/release/rss_daemon --update         # o -u: git pull --ff-only + cargo build --release
```

---

## Uso de la interfaz TUI

La pantalla se divide en **3 paneles**:
1. **Temas / Feeds (izquierda):** Árbol colapsable con `★ Todos`, cada tema (`▾` / `▸`) y sus feeds (`├─`). Seleccionar un nodo filtra el panel central.
2. **Artículos (centro):** Lista de noticias ordenadas por fecha (hora, fuente y título).
3. **Vista Previa (derecha):** Muestra fuente, fecha UTC, enlace y resumen limpio sin etiquetas HTML.

### Atajos globales (modo normal)

| Tecla | Acción |
| :--- | :--- |
| `Tab` / `h` / `l` / `←` / `→` | Cambiar el foco entre **Temas / Feeds** y **Artículos** |
| `/` | Activar filtro en vivo por título o fuente (`Enter` fija, `Esc` limpia) |
| `a` | Agregar una nueva URL RSS en 2 pasos (1: URL, 2: tema/categoría para el árbol) |
| `f` | Abrir el gestor completo de `feeds.txt` |
| `r` | Forzar sincronización manual inmediata |
| `v` | Cambiar filtro de estado (`Todos` → `Por leer` → `Importantes` → `Guardados` → `Leídos`) |
| `?` | Mostrar/ocultar la ayuda con los atajos de cada zona |
| `q` | Salir |

### Navegación en **Artículos**

| Tecla | Acción |
| :--- | :--- |
| `j` / `↓` | Siguiente noticia (`next`) |
| `k` / `↑` | Noticia anterior (`prev`) |
| `PgDn` / `Ctrl+d` | Avanzar 10 noticias |
| `PgUp` / `Ctrl+u` | Retroceder 10 noticias |
| `g` / `Inicio` | Ir a la primera noticia |
| `G` / `Fin` | Ir a la última noticia |
| `J` / `K` *(Shift+j/k)* | Hacer scroll abajo/arriba en la **Vista Previa** |
| `Enter` / `o` | Abrir el artículo seleccionado en el navegador (`xdg-open` / `open` / `start`) y marcarlo como leído |
| `m` | Alternar **Leído** (`✓`) / **Por leer** (`●`) |
| `M` *(Shift+m)* | Marcar todos los artículos visibles como **Leídos** |
| `i` / `*` | Marcar o desmarcar como **Importante** (`★`) |
| `s` | Guardar o quitar de **Por leer después** (`⚑`) |
| `d` / `Supr` | Eliminar el feed del artículo seleccionado (con confirmación) |

### Navegación en **Temas / Feeds** (árbol izquierdo)

| Tecla | Acción |
| :--- | :--- |
| `j` / `↓` y `k` / `↑` | Subir o bajar por el árbol |
| `Enter` / `Espacio` | Expandir/colapsar un tema o saltar a los artículos del nodo seleccionado |
| `a` | Agregar un feed dentro del tema seleccionado (o asignarle uno nuevo) |
| `e` | Renombrar la categoría seleccionada o cambiar el tag/categoría del feed seleccionado |
| `d` / `Supr` | Eliminar el feed o tema completo seleccionado de `feeds.txt` (con confirmación) |

### Gestor de `feeds.txt` (tecla `f`)

| Tecla | Acción |
| :--- | :--- |
| `j` / `↓` y `k` / `↑` | Seleccionar un feed |
| `a` | Agregar nueva URL |
| `e` | Editar la URL seleccionada |
| `d` / `Supr` | Eliminar la URL seleccionada |
| `Esc` / `f` / `q` | Volver a la vista principal |

---

## Persistencia e historial (`seen_ids.txt`)

- Cada artículo nuevo se registra en `seen_ids.txt` para no repetirse entre reinicios.
- Si deseas volver a descargar artículos antiguos desde cero, elimina `seen_ids.txt` antes de iniciar `rustrss`.
