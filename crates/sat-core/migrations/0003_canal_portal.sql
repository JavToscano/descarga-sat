-- 0003: canal de origen de la solicitud (soap = Descarga Masiva con e.firma, portal = RFC+CIEC).
ALTER TABLE solicitudes ADD COLUMN canal VARCHAR(16) NOT NULL DEFAULT 'soap';
