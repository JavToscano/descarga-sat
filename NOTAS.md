# Descarga SAT 0.1.0

Primera versión: cliente de escritorio para descargar CFDI del SAT desde el portal con RFC + CIEC.

## Qué hace
- Descarga masiva de comprobantes **Emitidos y Recibidos**: XML, PDF y metadatos (estado vigente/cancelado).
- El captcha lo resuelves tú; la CIEC vive solo en memoria durante la sesión y nunca se guarda ni se registra.
- Los XML y PDF se guardan en `<descargas>/<RFC>/portal/xml/<Recibidos|Emitidos>/<UUID>`, y se importan a la base de datos mes por mes.
- Reanudable: lo que ya está en disco se salta; las escrituras son atómicas.
- Los XML se piden con descargas simultáneas y los PDF van en una segunda pasada.
- Reportes (resumen por contribuyente, emisores en listas 69-B / no localizados del SAT) y exportación a CSV.
- Registros diarios (30 días) y diagnóstico automático de respuestas inesperadas del SAT, con botón para abrir la carpeta.

## Instalación
Descarga el instalador de tu sistema:
- **Windows:** `.exe` (NSIS) o `.msi`.
- **macOS:** `.dmg` para Apple Silicon (M1 o posterior).

Los instaladores **no están firmados**:
- En macOS, la primera vez abre la app con clic derecho → Abrir.
- En Windows, SmartScreen pedirá confirmar («Más información» → «Ejecutar de todas formas»).

## Requisitos
- Al abrirla por primera vez eliges la base de datos: SQLite (un archivo local, sin instalar nada) o un MySQL 8 accesible.
- RFC y CIEC del contribuyente.

## Conocido
- El instalador de Windows no se ha probado en ese sistema; la versión probada es macOS Apple Silicon. No hay versión para Mac Intel.
- El SAT limita las descargas de comprobantes; si lo alcanzas, la app se detiene y reanuda donde se quedó al volver a correrla.
