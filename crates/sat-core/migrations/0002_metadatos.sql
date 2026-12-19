-- 0002: metadatos idempotentes + fecha de cancelación en cfdi.
ALTER TABLE cfdi ADD COLUMN d_fecha_cancelacion DATETIME NULL;
ALTER TABLE metadatos ADD UNIQUE KEY uq_solicitud_uuid (solicitud_id, uuid);
