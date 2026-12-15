# Arquitectura y Reglas del Proyecto `rss_daemon`

- **Cero dependencias C/C++:** Prohibido introducir crates con enlaces FFI o dependencias del sistema (ej. `openssl-sys`, `libsqlite3-sys`). TLS debe mantenerse estrictamente sobre `rustls`.
- **Concurrencia:** Las descargas HTTP de los ~100 feeds se limitan mediante `tokio::sync::Semaphore` (20 conexiones simultáneas) y respetan `ETag` / `Last-Modified` para recibir `304 Not Modified`.
- **Persistencia:** Estado deduplicado en archivo plano (`seen_ids.txt`) con rotación FIFO de 10,000 registros y escritura atómica (`seen_ids.tmp` + `rename`).
- **Interfaz:** Soporta modo `--headless` (stdout estructurado) y TUI interactiva (`ratatui` + `crossterm`) con apertura de enlaces delegada al SO (`xdg-open`/`open`/`start`).
