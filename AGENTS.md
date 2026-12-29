# Instrucciones para agentes

Descarga SAT: cliente de escritorio para la descarga masiva de CFDI del SAT desde el portal, con RFC + CIEC
(XML, PDF y metadatos). No usa e.firma: el canal del servicio SOAP se eliminó y no debe volver a agregarse
sin que lo pida el usuario.

## Reglas

- **Sin atribución a IA.** Ningún commit, PR, código, comentario o documento debe mencionar a una IA
  ni a un asistente: nada de `Co-Authored-By`, «Generated with…» ni firmas similares.
  Los commits van solo a nombre de quien los hace.
- **Credenciales.** La CIEC nunca se guardan en disco ni en logs; viven en memoria
  durante la sesión. No las pidas por chat, no las escribas en código, fixtures ni trazas.
- **Captcha manual.** El captcha del portal lo resuelve la persona. No se automatiza ni se evade.
- **Portal del SAT.** Una sola sesión a la vez. Los XML se piden con hasta 250 descargas simultáneas (como el
  programa original) y los PDF van en una segunda pasada, después de todos los XML y los metadatos. Si el SAT
  empieza a rechazar o a cortar la sesión, baja `Opciones.paralelo` antes de tocar otra cosa.
- **No versionar** material de ingeniería inversa del programa original ni datos reales de contribuyentes
  (RFC, XML, PDF, trazas). Ver `.gitignore`.
- **Cada push debe pasar las pruebas.** No hay CI por push: lo garantiza el hook `.githooks/pre-push`
  (clippy, `cargo test` con MySQL y `pnpm check`/`build`). Actívalo una vez por clon con
  `git config core.hooksPath .githooks` y no uses `--no-verify`. El workflow de release también corre las
  pruebas antes de construir instaladores.
- **Idioma.** Textos de la interfaz, mensajes de error y documentación en español.

## Base de datos

Hay dos motores, SQLite y MySQL (`sat_core::db::Db`), a elección del usuario en el primer arranque.

- Cada consulta se escribe una vez dentro de `en_db!`; donde el dialecto difiere se usa `Db::sql` o `Db::al_duplicar`.
  Evita `IF()`, `FIELD()` y `DATE_FORMAT()`, que no existen en SQLite.
- Cada cambio de esquema lleva dos migraciones: `crates/sat-core/migrations/` (MySQL) y `migrations_sqlite/`.
  No edites una migración ya publicada.
- Las pruebas de base corren siempre en SQLite y además en MySQL si `DATABASE_URL` está definida (`tests/common`).

## Diagnóstico

La app registra todo lo necesario para arreglar errores en `<datos de la app>/logs/` (en macOS:
`~/Library/Application Support/descarga-sat/logs/`; botón «Abrir carpeta de registros» en Configuración):

- `descarga-sat.log.<fecha>`: registro diario (30 días) con cada corrida del portal (parámetros, consultas, tramos,
  XML/PDF fallidos, importaciones, resumen), errores de la interfaz (`target: ui`) y pánicos. Nunca lleva la CIEC.
- `diagnostico/<fecha>_<motivo>/`: cuando el portal responde algo inesperado (XML que no es XML, cuota, login, página de
  error…) se guarda `respuesta.bin` (lo que devolvió el SAT) y `historial.txt` (las últimas 60 peticiones con estado,
  tamaño y tiempo; de los POST solo los nombres de campo). Máximo 60 carpetas.
- Primer paso al investigar un fallo: leer el log del día y la carpeta de diagnóstico más reciente antes de suponer causas.
- `PORTAL_TRACE_DIR=/ruta` sigue existiendo para volcar TODAS las peticiones (contiene datos del contribuyente).

## Estructura

- `crates/sat-core`: librería (`sat_core`) y CLI `satctl`. Canal portal (`portal/`), importación a la base, reportes, listas negras.
- `crates/sat-mock`: simulador (wiremock) del portal del SAT, para pruebas sin red.
- `sat-app/`: app Tauri 2 (`src-tauri/`, Rust) con interfaz Svelte 5 + TypeScript + Tailwind 4 + shadcn-svelte (`src/`).

## Comandos

MySQL de desarrollo (puerto 3410, contraseña `dev`):

```bash
docker compose up -d
export DATABASE_URL=mysql://root:dev@127.0.0.1:3410/descarga_sat
```

Rust (desde la raíz):

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

App (desde `sat-app/`, con `pnpm`):

```bash
pnpm install
pnpm check            # tipos Svelte/TS
pnpm build            # frontend
pnpm tauri dev        # desarrollo
pnpm tauri build --bundles app   # .app de macOS
```

Para depurar el portal real: `PORTAL_TRACE_DIR=/ruta` vuelca cada petición y respuesta (la contraseña se redacta,
pero el volcado contiene datos del contribuyente: no lo subas ni lo compartas).

## Convenciones

- Rust: `clippy::unwrap_used` está denegado; usa `?` o `expect` solo en pruebas (`#![allow(...)]` en el archivo).
- Toda mejora de lógica lleva prueba; el portal se prueba contra `sat-mock`, no contra el SAT.
- La interfaz debe ser responsiva (sin anchos fijos) y el avance de trabajos largos no debe perderse al cambiar de vista.
- Las descargas se guardan en `<descargas>/<RFC>/portal/xml/<Recibidos|Emitidos>/<UUID>.xml|pdf` y se importan
  a la base de datos mes por mes; las escrituras son atómicas (`.part` y renombrar) para poder reanudar.
