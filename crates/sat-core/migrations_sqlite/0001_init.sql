-- Esquema SQLite equivalente a ../migrations (MySQL) 0001–0004.
-- COLLATE NOCASE imita la comparación sin mayúsculas de MySQL en RFC y UUID.
-- ponytail: credenciales_csd no se crea; nada la usa desde que se quitó la e.firma.
CREATE TABLE contribuyentes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  rfc TEXT NOT NULL UNIQUE COLLATE NOCASE,
  nombre TEXT NOT NULL DEFAULT '' COLLATE NOCASE,
  regimen TEXT,
  activo BOOLEAN NOT NULL DEFAULT 1,
  creado_en DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE solicitudes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  contribuyente_id INTEGER NOT NULL REFERENCES contribuyentes(id),
  id_local TEXT NOT NULL,
  id_sat TEXT,
  id_sat_case TEXT,
  i_tipo_tarea INTEGER NOT NULL,
  s_tipo_tarea TEXT NOT NULL,
  familia TEXT NOT NULL CHECK (familia IN ('CFDI','RETENCION','META')),
  rfc_solicitante TEXT NOT NULL COLLATE NOCASE,
  rfc_emisor TEXT COLLATE NOCASE,
  fecha_ini DATETIME NOT NULL,
  fecha_fin DATETIME NOT NULL,
  i_estado_solicitud INTEGER NOT NULL DEFAULT 1,
  s_estatus TEXT,
  i_estatus_descarga INTEGER NOT NULL DEFAULT 1,
  s_descarga TEXT,
  numero_cfdis INTEGER,
  reintentos INTEGER NOT NULL DEFAULT 0,
  s_usuario TEXT,
  d_fecha_solicitud DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  d_fecha_descarga DATETIME,
  canal TEXT NOT NULL DEFAULT 'soap'
);
CREATE INDEX idx_estado ON solicitudes (i_estado_solicitud);
CREATE INDEX idx_contrib_estado ON solicitudes (contribuyente_id, i_estado_solicitud);

CREATE TABLE paquetes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  solicitud_id INTEGER NOT NULL REFERENCES solicitudes(id) ON DELETE CASCADE,
  s_paquete TEXT NOT NULL,
  s_codigo INTEGER,
  s_mensaje TEXT,
  i_estatus_descarga INTEGER NOT NULL DEFAULT 1,
  i_num_registros INTEGER,
  b_importado BOOLEAN NOT NULL DEFAULT 0,
  s_ruta_descarga TEXT,
  d_fecha_descarga DATETIME,
  b_descarga BOOLEAN NOT NULL DEFAULT 0,
  s_usuario TEXT,
  UNIQUE (solicitud_id, s_paquete)
);

CREATE TABLE cfdi (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  uuid TEXT NOT NULL UNIQUE COLLATE NOCASE,
  s_folio TEXT,
  s_rfc_emisor TEXT COLLATE NOCASE,
  s_nombre_emisor TEXT,
  s_rfc_receptor TEXT COLLATE NOCASE,
  s_nombre_receptor TEXT,
  s_pac TEXT,
  d_fecha_emision DATETIME,
  d_fecha_certificacion DATETIME,
  d_total NUMERIC,
  s_tipo_comprobante TEXT,
  s_estatus_cancelacion TEXT,
  i_estado_comprobante INTEGER,
  s_motivo TEXT,
  s_folio_sustitucion TEXT,
  contribuyente_id INTEGER,
  b_descargado BOOLEAN NOT NULL DEFAULT 0,
  xml_path TEXT,
  d_fecha_cancelacion DATETIME
);
CREATE INDEX idx_emisor ON cfdi (s_rfc_emisor, d_fecha_emision);
CREATE INDEX idx_receptor ON cfdi (s_rfc_receptor, d_fecha_emision);
-- Los reportes agregan por contribuyente.
CREATE INDEX idx_cfdi_contrib ON cfdi (contribuyente_id);

CREATE TABLE metadatos (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  solicitud_id INTEGER NOT NULL REFERENCES solicitudes(id) ON DELETE CASCADE,
  uuid TEXT NOT NULL COLLATE NOCASE,
  anio INTEGER NOT NULL,
  mes INTEGER NOT NULL,
  cantidad INTEGER NOT NULL DEFAULT 0,
  mensaje_respuesta TEXT,
  ruta_descarga TEXT,
  asegura_descarga BOOLEAN NOT NULL DEFAULT 0,
  importado BOOLEAN NOT NULL DEFAULT 0,
  UNIQUE (solicitud_id, uuid)
);
CREATE INDEX idx_anio_mes ON metadatos (anio, mes);
CREATE INDEX idx_uuid ON metadatos (uuid);

CREATE TABLE parametros (
  clave TEXT NOT NULL,
  contribuyente_id INTEGER NOT NULL DEFAULT 0, -- 0 = alcance APP
  valor TEXT NOT NULL,
  alcance TEXT NOT NULL DEFAULT 'APP' CHECK (alcance IN ('APP','CONTRIBUYENTE')),
  PRIMARY KEY (clave, contribuyente_id)
);

CREATE TABLE audit_trail (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts DATETIME NOT NULL DEFAULT (strftime('%Y-%m-%d %H:%M:%f','now')),
  nivel TEXT NOT NULL,
  entidad TEXT NOT NULL,
  entidad_id TEXT,
  mensaje TEXT NOT NULL,
  payload TEXT
);
CREATE INDEX idx_entidad_ts ON audit_trail (entidad, ts);

CREATE TABLE listas_negras (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  lista TEXT NOT NULL,
  rfc TEXT NOT NULL COLLATE NOCASE,
  nombre TEXT,
  situacion TEXT,
  f_publicacion DATE,
  f_desvirtuado DATE,
  f_definitivo DATE,
  f_sentencia DATE,
  episodio INTEGER NOT NULL DEFAULT 1,
  vigente INTEGER NOT NULL DEFAULT 1,
  UNIQUE (lista, rfc, episodio)
);
CREATE INDEX idx_rfc ON listas_negras (rfc);

CREATE TABLE listas_actualizaciones (
  lista TEXT PRIMARY KEY,
  sha256 TEXT NOT NULL,
  fecha_corte TEXT,
  registros INTEGER NOT NULL,
  d_actualizada DATETIME NOT NULL
);
