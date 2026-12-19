# Descarga SAT 0.1.0

Primera versión: cliente de escritorio para descargar CFDI del SAT desde el portal con RFC + CIEC.

## Qué hace
- Descarga masiva de comprobantes **Emitidos y Recibidos**: XML, PDF y metadatos (estado vigente/cancelado).
- El captcha lo resuelves tú; la CIEC vive solo en memoria durante la sesión y nunca se guarda ni se registra.
- Los XML y PDF se guardan en `<descargas>/<RFC>/portal/xml/<Recibidos|Emitidos>/<UUID>`, y se importan a MySQL mes por mes.
- Reanudable: lo que ya está en disco se salta; las escrituras son atómicas.
- Los XML se piden con descargas simultáneas y los PDF van en una segunda pasada.
- Reportes (resumen por contribuyente, emisores en listas 69-B / no localizados del SAT) y exportación a CSV.
- Registros diarios (30 días) y diagnóstico automático de respuestas inesperadas del SAT, con botón para abrir la carpeta.

## Instalación
Descarga el instalador de tu sistema:
- **Windows:** `.exe` (NSIS) o `.msi`.
- **macOS:** `.dmg` (`macos-arm64` para Apple Silicon, `macos-x64` para Intel).

Los instaladores **no están firmados**:
- En macOS, la primera vez abre la app con clic derecho → Abrir.
- En Windows, SmartScreen pedirá confirmar («Más información» → «Ejecutar de todas formas»).

## Requisitos
- MySQL 8 accesible (la dirección se configura en Configuración).
- RFC y CIEC del contribuyente.

## Conocido
- Los instaladores de Windows y de macOS Intel no se han probado en esos sistemas; la versión probada es macOS Apple Silicon.
- El SAT limita las descargas de comprobantes; si lo alcanzas, la app se detiene y reanuda donde se quedó al volver a correrla.
