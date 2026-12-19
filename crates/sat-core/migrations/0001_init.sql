-- 0001: esquema núcleo (design §5). Idempotente vía sqlx::migrate (tabla _sqlx_migrations)
-- y CREATE TABLE IF NOT EXISTS.
CREATE TABLE IF NOT EXISTS contribuyentes (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  rfc CHAR(13) NOT NULL UNIQUE,
  nombre VARCHAR(255) NOT NULL DEFAULT '',
  regimen VARCHAR(64) NULL,
  activo BOOLEAN NOT NULL DEFAULT TRUE,
  creado_en DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS credenciales_csd (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  contribuyente_id BIGINT NOT NULL,
  asunto CHAR(64) NOT NULL,
  serial VARCHAR(64) NOT NULL,
  not_before DATETIME NOT NULL,
  not_after DATETIME NOT NULL,
  issuer VARCHAR(512) NOT NULL,
  pfx_path VARCHAR(512) NOT NULL,
  keyring_ref VARCHAR(255) NULL,
  pass_cifrado VARBINARY(256) NULL,
  UNIQUE (contribuyente_id, asunto),
  FOREIGN KEY (contribuyente_id) REFERENCES contribuyentes(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS solicitudes (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  contribuyente_id BIGINT NOT NULL,
  id_local VARCHAR(36) NOT NULL,
  id_sat VARCHAR(64) NULL,
  id_sat_case VARCHAR(64) NULL,
  i_tipo_tarea TINYINT NOT NULL,
  s_tipo_tarea VARCHAR(32) NOT NULL,
  familia ENUM('CFDI','RETENCION','META') NOT NULL,
  rfc_solicitante CHAR(13) NOT NULL,
  rfc_emisor CHAR(13) NULL,
  fecha_ini DATETIME NOT NULL,
  fecha_fin DATETIME NOT NULL,
  i_estado_solicitud TINYINT NOT NULL DEFAULT 1,
  s_estatus VARCHAR(32) NULL,
  i_estatus_descarga TINYINT NOT NULL DEFAULT 1,
  s_descarga VARCHAR(32) NULL,
  numero_cfdis INT NULL,
  reintentos INT NOT NULL DEFAULT 0,
  s_usuario VARCHAR(64) NULL,
  d_fecha_solicitud DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  d_fecha_descarga DATETIME NULL,
  INDEX idx_estado (i_estado_solicitud),
  INDEX idx_contrib_estado (contribuyente_id, i_estado_solicitud),
  FOREIGN KEY (contribuyente_id) REFERENCES contribuyentes(id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS paquetes (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  solicitud_id BIGINT NOT NULL,
  s_paquete VARCHAR(128) NOT NULL,
  s_codigo INT NULL,
  s_mensaje VARCHAR(256) NULL,
  i_estatus_descarga TINYINT NOT NULL DEFAULT 1,
  i_num_registros INT NULL,
  b_importado BOOLEAN NOT NULL DEFAULT FALSE,
  s_ruta_descarga VARCHAR(512) NULL,
  d_fecha_descarga DATETIME NULL,
  b_descarga BOOLEAN NOT NULL DEFAULT FALSE,
  s_usuario VARCHAR(64) NULL,
  UNIQUE (solicitud_id, s_paquete),
  FOREIGN KEY (solicitud_id) REFERENCES solicitudes(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS cfdi (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  uuid CHAR(36) NOT NULL UNIQUE,
  s_folio VARCHAR(64) NULL,
  s_rfc_emisor CHAR(13) NULL,
  s_nombre_emisor VARCHAR(255) NULL,
  s_rfc_receptor CHAR(13) NULL,
  s_nombre_receptor VARCHAR(255) NULL,
  s_pac VARCHAR(64) NULL,
  d_fecha_emision DATETIME NULL,
  d_fecha_certificacion DATETIME NULL,
  d_total DECIMAL(18,2) NULL,
  s_tipo_comprobante CHAR(3) NULL,
  s_estatus_cancelacion VARCHAR(32) NULL,
  i_estado_comprobante TINYINT NULL,
  s_motivo VARCHAR(255) NULL,
  s_folio_sustitucion VARCHAR(64) NULL,
  contribuyente_id BIGINT NULL,
  b_descargado BOOLEAN NOT NULL DEFAULT FALSE,
  xml_path VARCHAR(512) NULL,
  INDEX idx_emisor (s_rfc_emisor, d_fecha_emision),
  INDEX idx_receptor (s_rfc_receptor, d_fecha_emision)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS metadatos (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  solicitud_id BIGINT NOT NULL,
  uuid CHAR(36) NOT NULL,
  anio SMALLINT NOT NULL,
  mes TINYINT NOT NULL,
  cantidad INT NOT NULL DEFAULT 0,
  mensaje_respuesta VARCHAR(256) NULL,
  ruta_descarga VARCHAR(512) NULL,
  asegura_descarga BOOLEAN NOT NULL DEFAULT FALSE,
  importado BOOLEAN NOT NULL DEFAULT FALSE,
  INDEX idx_anio_mes (anio, mes),
  INDEX idx_uuid (uuid),
  FOREIGN KEY (solicitud_id) REFERENCES solicitudes(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS parametros (
  clave VARCHAR(128) NOT NULL,
  contribuyente_id BIGINT NOT NULL DEFAULT 0,  -- 0 = alcance APP
  valor JSON NOT NULL,
  alcance ENUM('APP','CONTRIBUYENTE') NOT NULL DEFAULT 'APP',
  PRIMARY KEY (clave, contribuyente_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS audit_trail (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  ts DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  nivel VARCHAR(16) NOT NULL,
  entidad VARCHAR(64) NOT NULL,
  entidad_id VARCHAR(64) NULL,
  mensaje TEXT NOT NULL,
  payload JSON NULL,
  INDEX idx_entidad_ts (entidad, ts)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
