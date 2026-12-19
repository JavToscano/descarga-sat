//! Partición adaptativa de rangos (el portal solo muestra 500 registros por consulta).
//! El original baja mes → día → mitades → bloques de 6 h → hora; aquí se baja hasta 1 s,
//! así que ninguna consulta queda truncada salvo que 500 CFDI caigan en el mismo segundo.
use chrono::{Duration, NaiveDateTime, Timelike};

/// Rango con ambos extremos inclusivos (el fin termina en :59 como en el portal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rango {
    pub ini: NaiveDateTime,
    pub fin: NaiveDateTime,
}

impl Rango {
    pub fn segundos(&self) -> i64 {
        (self.fin - self.ini).num_seconds() + 1
    }
}

/// Divide un rango; `None` si ya es de 1 segundo.
pub fn partir(r: Rango) -> Option<Vec<Rango>> {
    let total = r.segundos();
    if total <= 1 {
        return None;
    }
    // > 1 día: por día natural.
    if total > 86_400 || r.ini.date() != r.fin.date() {
        let mut out = vec![];
        let mut ini = r.ini;
        while ini <= r.fin {
            let fin_dia = ini.date().and_hms_opt(23, 59, 59)?;
            let fin = fin_dia.min(r.fin);
            out.push(Rango { ini, fin });
            ini = fin + Duration::seconds(1);
        }
        return (out.len() > 1).then_some(out).or_else(|| mitad(r));
    }
    mitad(r)
}

fn mitad(r: Rango) -> Option<Vec<Rango>> {
    let total = r.segundos();
    if total <= 1 {
        return None;
    }
    // Corta en frontera de hora/minuto cuando se puede, para que sea legible.
    let mut corte = r.ini + Duration::seconds(total / 2);
    if total > 7_200 {
        corte = corte.with_minute(0)?.with_second(0)?;
    } else if total > 120 {
        corte = corte.with_second(0)?;
    }
    if corte <= r.ini {
        corte = r.ini + Duration::seconds(total / 2);
    }
    Some(vec![
        Rango {
            ini: r.ini,
            fin: corte - Duration::seconds(1),
        },
        Rango {
            ini: corte,
            fin: r.fin,
        },
    ])
}

/// Meses naturales cubiertos por `[desde, hasta]`, recortados al rango pedido.
pub fn meses(desde: NaiveDateTime, hasta: NaiveDateTime) -> Vec<Rango> {
    use chrono::Datelike;
    let mut out = vec![];
    let mut ini = desde;
    while ini <= hasta {
        let (y, m) = (ini.year(), ini.month());
        let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
        let fin_mes = chrono::NaiveDate::from_ymd_opt(ny, nm, 1)
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .map(|d| d - Duration::seconds(1))
            .unwrap_or(hasta);
        let fin = fin_mes.min(hasta);
        out.push(Rango { ini, fin });
        ini = fin + Duration::seconds(1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn dt(y: i32, m: u32, d: u32, h: u32, mi: u32, s: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, mi, s)
            .unwrap()
    }

    #[test]
    fn meses_cubre_sin_huecos() {
        let r = meses(dt(2025, 1, 15, 0, 0, 0), dt(2025, 3, 10, 23, 59, 59));
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].fin, dt(2025, 1, 31, 23, 59, 59));
        assert_eq!(r[1].ini, dt(2025, 2, 1, 0, 0, 0));
        assert_eq!(r[2].fin, dt(2025, 3, 10, 23, 59, 59));
    }

    #[test]
    fn mes_se_parte_en_dias_y_luego_en_mitades() {
        let mes = Rango {
            ini: dt(2025, 1, 1, 0, 0, 0),
            fin: dt(2025, 1, 31, 23, 59, 59),
        };
        let dias = partir(mes).unwrap();
        assert_eq!(dias.len(), 31);
        let mit = partir(dias[0]).unwrap();
        assert_eq!(
            mit[0],
            Rango {
                ini: dt(2025, 1, 1, 0, 0, 0),
                fin: dt(2025, 1, 1, 11, 59, 59)
            }
        );
        assert_eq!(mit[1].ini, dt(2025, 1, 1, 12, 0, 0));
    }

    #[test]
    fn baja_hasta_un_segundo_sin_perder_ni_solapar() {
        let mut pend = vec![Rango {
            ini: dt(2025, 1, 1, 0, 0, 0),
            fin: dt(2025, 1, 1, 23, 59, 59),
        }];
        let mut hojas = vec![];
        while let Some(r) = pend.pop() {
            match partir(r) {
                Some(h) if r.segundos() > 60 => pend.extend(h),
                _ => hojas.push(r),
            }
        }
        hojas.sort_by_key(|r| r.ini);
        assert_eq!(hojas.iter().map(Rango::segundos).sum::<i64>(), 86_400);
        for w in hojas.windows(2) {
            assert_eq!(w[0].fin + Duration::seconds(1), w[1].ini);
        }
        assert!(partir(Rango {
            ini: dt(2025, 1, 1, 0, 0, 0),
            fin: dt(2025, 1, 1, 0, 0, 0)
        })
        .is_none());
    }
}
