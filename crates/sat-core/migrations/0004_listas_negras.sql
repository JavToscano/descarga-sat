-- 0004: listados públicos del SAT (69-B, 69-B Bis, no localizados). Llave de cruce: RFC.
CREATE TABLE IF NOT EXISTS listas_negras (
  id BIGINT AUTO_INCREMENT PRIMARY KEY,
  lista VARCHAR(16) NOT NULL,
  rfc VARCHAR(13) NOT NULL,
  nombre VARCHAR(1024) NULL,
  situacion VARCHAR(40) NULL,
  f_publicacion DATE NULL,
  f_desvirtuado DATE NULL,
  f_definitivo DATE NULL,
  f_sentencia DATE NULL,
  -- Un RFC puede tener varios episodios (p. ej. sentencia favorable y luego definitivo otra vez).
  episodio SMALLINT NOT NULL DEFAULT 1,
  vigente TINYINT NOT NULL DEFAULT 1,
  UNIQUE KEY uq_lista_rfc_ep (lista, rfc, episodio),
  INDEX idx_rfc (rfc)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS listas_actualizaciones (
  lista VARCHAR(16) PRIMARY KEY,
  sha256 CHAR(64) NOT NULL,
  fecha_corte VARCHAR(120) NULL,
  registros INT NOT NULL,
  d_actualizada DATETIME NOT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
