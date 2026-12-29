# Descarga SAT

Cliente de escritorio para la **descarga masiva de CFDI** del SAT desde el portal, con **RFC + CIEC**: XML, PDF y metadatos (vigente o cancelado), de comprobantes emitidos y recibidos. Los datos se importan a una base de datos (SQLite o MySQL) para consultarlos y sacar reportes.

No usa e.firma ni el servicio SOAP de descarga masiva: entra al portal como lo haría una persona. El captcha lo resuelves tú.

## Capturas

Con datos de ejemplo.

| Primer arranque: elegir la base de datos | Descarga por el portal |
| --- | --- |
| ![Pantalla para elegir SQLite o MySQL](capturas/primer-arranque.png) | ![Formulario de descarga con resumen y avance](capturas/portal.png) |

| Historial | Reportes |
| --- | --- |
| ![Historial de descargas](capturas/historial.png) | ![Resumen por contribuyente](capturas/reportes.png) |

![Configuración: base de datos, carpeta de descargas y registros](capturas/configuracion.png)

## Instalación

Descarga el instalador de tu sistema en la página de [Releases](https://github.com/JavToscano/descarga-sat/releases):

- **Windows:** `.exe` o `.msi`.
- **macOS:** `.dmg` para Apple Silicon (M1 o posterior).

Los instaladores no están firmados. En macOS abre la app la primera vez con clic derecho → Abrir; en Windows, SmartScreen pedirá «Más información» → «Ejecutar de todas formas».

La primera vez que la abres eliges dónde guardar los datos:

- **SQLite (portátil):** un solo archivo, sin instalar nada. Por omisión es `descarga-sat.db` en los datos de la app; puedes indicar otra ruta.
- **MySQL:** un **MySQL 8** al que la app pueda conectarse. Si no tienes uno, `docker compose up -d` levanta uno en el puerto 3410 (`mysql://root:dev@127.0.0.1:3410/descarga_sat`).

La elección se puede cambiar en **Configuración**, pero los datos no se copian de una base a otra. Las instalaciones que ya usaban MySQL y habían guardado su configuración siguen igual, sin preguntar.

## Uso

1. En **Contribuyentes**, agrega el RFC que vas a descargar.
2. En **Portal**, elige el contribuyente, el tipo (emitidos, recibidos o ambos) y el periodo, escribe tu CIEC y pulsa **Descargar**.
3. Escribe el captcha cuando la app lo muestre.
4. Espera: la pantalla muestra el avance y un resumen al terminar. Puedes cambiar de vista sin perder el avance, y detener la descarga cuando quieras.

La corrida baja primero todos los XML, luego los metadatos y al final los PDF. Si el SAT corta o cierras la app, vuelve a correr el mismo periodo: lo que ya está en disco se salta y continúa donde se quedó.

Los archivos se guardan en `<descargas>/<RFC>/portal/xml/<Recibidos|Emitidos>/<UUID>.xml` y `.pdf`. La carpeta de descargas se cambia en Configuración; por omisión es `descargas` dentro de los datos de la app.

Otras vistas:

- **Historial:** las corridas que se han importado.
- **Reportes:** resumen por contribuyente y emisores que aparecen en las listas del SAT (69-B, no localizados), con exportación a CSV.

## Privacidad y seguridad

- La **CIEC nunca se guarda**: vive en memoria durante la sesión y no aparece en los registros.
- El **captcha** lo resuelve la persona; no se automatiza.
- La app abre **una sola sesión** con el SAT a la vez.
- Todo se queda en tu equipo y en tu base de datos; no se envía nada a terceros.

## Registros y diagnóstico

La app guarda un registro diario (30 días) de cada corrida y, cuando el SAT responde algo inesperado, la respuesta exacta para poder revisarla. Se abren desde **Configuración → Abrir carpeta de registros**. En macOS están en `~/Library/Application Support/descarga-sat/logs/`. Esos archivos pueden contener datos del contribuyente: no los compartas sin revisarlos.

## Límites del SAT

El portal limita las descargas de comprobantes. Si lo alcanzas, la app se detiene, te muestra el mensaje del SAT y puedes volver a correrla más tarde para completar lo que falte.

## Desarrollo

Requisitos: Rust estable, Node 22 con `pnpm`, Docker (para probar con MySQL) y las [dependencias de Tauri 2](https://tauri.app/start/prerequisites/).

```bash
docker compose up -d
export DATABASE_URL=mysql://root:dev@127.0.0.1:3410/descarga_sat

cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

cd sat-app
pnpm install
pnpm check
pnpm tauri dev                    # desarrollo
pnpm tauri build --bundles app    # .app de macOS
```

Estructura:

- `crates/sat-core`: librería y CLI `satctl` (canal portal, importación a la base, reportes, listas del SAT).
- `crates/sat-mock`: simulador del portal para pruebas sin red.
- `sat-app/`: app Tauri 2 con interfaz Svelte 5 + TypeScript + Tailwind.

Antes de subir cambios activa el hook que corre las pruebas en cada push:

```bash
git config core.hooksPath .githooks
```

Las instrucciones para quien contribuya están en [AGENTS.md](AGENTS.md).
