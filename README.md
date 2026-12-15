# `rss_daemon`

Lector y demonio RSS/Atom/JSON Feed minimalista en Rust puro, con modo TUI interactivo y modo consola (`--headless`).

---

## Requisitos y compilación

Compila el binario optimizado en modo release:

```bash
cargo build --release
```

El ejecutable se generará en `./target/release/rss_daemon`.

---

## Configurar tus feeds (`feeds.txt`)

Edita el archivo [feeds.txt](feeds.txt) en la raíz del proyecto colocando **una URL por línea** (soporta RSS 2.0, Atom y JSON Feed). Los encabezados con `#` funcionan como **temas/categorías** en el árbol lateral izquierdo:

```text
# Rust
https://blog.rust-lang.org/feed.xml
https://this-week-in-rust.org/rss.xml

# Tech & News
https://hnrss.org/frontpage
```

- Puedes borrar los feeds de ejemplo y organizar tus propios temas con `# Nombre del Tema`.
- También puedes **agregar, editar o eliminar feeds directamente desde la TUI** (sin reiniciar) usando el árbol lateral o las teclas `a` y `f`.

---

## Modos de ejecución y filtrado

### 1. Modo TUI interactivo (por defecto)
```bash
./target/release/rss_daemon
```

### 2. Pre-filtrado por palabras clave (`--filter` / `-f`)
Descarga todos los feeds, pero solo guarda y muestra artículos cuyo título o resumen contenga al menos una de las palabras indicadas (sin distinguir mayúsculas/minúsculas):

```bash
./target/release/rss_daemon --filter rust linux seguridad
```

### 3. Modo consola continuo (`--headless` / `-c`)
Imprime los artículos nuevos directamente en la salida estándar conforme llegan (cada 300 segundos):

```bash
./target/release/rss_daemon --headless
./target/release/rss_daemon --headless --filter rust linux
```

---

## Atajos en la interfaz TUI

La interfaz se divide en 3 paneles: **Temas / Feeds** (izquierda), **Artículos** (centro) y **Vista Previa** (derecha).

| Tecla | Acción |
| :--- | :--- |
| `Tab` / `h` / `l` / `←` / `→` | Cambiar el foco entre el árbol lateral (`Temas / Feeds`) y la lista de `Artículos` |
| `j` / `↓` | Siguiente noticia (o bajar en el árbol activo) |
| `k` / `↑` | Noticia anterior (o subir en el árbol activo) |
| `PgDn` / `Ctrl+d` y `PgUp` / `Ctrl+u` | Avanzar o retroceder 10 noticias |
| `g` / `Inicio` y `G` / `Fin` | Ir a la primera o última noticia |
| `J` / `K` *(Shift+j/k)* | Hacer scroll abajo/arriba en la **Vista Previa** |
| `Enter` / `Espacio` *(en el árbol)* | Expandir/colapsar un tema o saltar a los artículos del nodo seleccionado |
| `d` / `Supr` *(en el árbol)* | Eliminar el feed seleccionado de `feeds.txt` |
| `/` | Activar filtro en vivo por título o fuente (`Enter` fija, `Esc` limpia) |
| `a` | Agregar una nueva URL RSS a `feeds.txt` (bajo el tema seleccionado si estás en uno) |
| `f` | Abrir el gestor completo de `feeds.txt` (`a` agregar, `e` editar, `d` eliminar, `Esc`/`f` volver) |
| `r` | Forzar sincronización manual inmediata |
| `Enter` / `o` *(en artículos)* | Abrir el artículo seleccionado en el navegador del sistema |
| `q` | Salir |

---

## Persistencia e historial (`seen_ids.txt`)

- El demonio sincroniza los feeds cada **300 segundos** (5 minutos) con hasta **20 conexiones simultáneas** y respeta cabeceras HTTP `ETag` / `Last-Modified` (`304 Not Modified`).
- Los IDs ya vistos se guardan en `seen_ids.txt` (con rotación FIFO de hasta 10,000 registros y escritura atómica) para no repetir artículos entre reinicios.
- Si quieres volver a cargar artículos antiguos desde cero, elimina `seen_ids.txt` antes de iniciar el programa.
