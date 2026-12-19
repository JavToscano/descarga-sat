//! Segmentador de periodos de metadatos (F2.9, FR-12). FLUJO §4.2.
//! Mismo año y mes → 1 tramo; mismo año → mensuales; distinto año → anuales.
use chrono::{Datelike, NaiveDate, NaiveDateTime};

fn end_of_day(d: NaiveDate) -> NaiveDateTime {
    d.and_hms_opt(23, 59, 59).unwrap_or_default()
}
fn start_of_day(d: NaiveDate) -> NaiveDateTime {
    d.and_hms_opt(0, 0, 0).unwrap_or_default()
}
fn last_day_of_month(y: i32, m: u32) -> NaiveDate {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .unwrap_or_default()
}

/// Devuelve los segmentos `[inicio, fin]`; vacío si `ini > fin`.
pub fn segmentar(ini: NaiveDateTime, fin: NaiveDateTime) -> Vec<(NaiveDateTime, NaiveDateTime)> {
    if ini > fin {
        return vec![];
    }
    if ini.year() == fin.year() && ini.month() == fin.month() {
        return vec![(ini, fin)];
    }
    let mut out = vec![];
    if ini.year() == fin.year() {
        // mensuales
        let mut cur = ini;
        loop {
            let ld = last_day_of_month(cur.year(), cur.month());
            let seg_end = if cur.year() == fin.year() && cur.month() == fin.month() { fin } else { end_of_day(ld) };
            out.push((cur, seg_end));
            if seg_end >= fin {
                break;
            }
            let next = ld.succ_opt().unwrap_or(ld);
            cur = start_of_day(next);
        }
    } else {
        // anuales
        let mut cur = ini;
        loop {
            let seg_end = if cur.year() == fin.year() {
                fin
            } else {
                end_of_day(NaiveDate::from_ymd_opt(cur.year(), 12, 31).unwrap_or_default())
            };
            out.push((cur, seg_end));
            if seg_end >= fin {
                break;
            }
            cur = start_of_day(NaiveDate::from_ymd_opt(cur.year() + 1, 1, 1).unwrap_or_default());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(y: i32, m: u32, d: u32, h: u32, mi: u32, s: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, mi, s).unwrap()
    }

    #[test]
    fn same_month_single_segment() {
        let r = segmentar(dt(2024, 3, 5, 0, 0, 0), dt(2024, 3, 20, 0, 0, 0));
        assert_eq!(r, vec![(dt(2024, 3, 5, 0, 0, 0), dt(2024, 3, 20, 0, 0, 0))]);
    }

    #[test]
    fn same_year_monthly_with_leap_february() {
        let r = segmentar(dt(2024, 1, 15, 0, 0, 0), dt(2024, 3, 10, 12, 0, 0));
        assert_eq!(
            r,
            vec![
                (dt(2024, 1, 15, 0, 0, 0), dt(2024, 1, 31, 23, 59, 59)),
                (dt(2024, 2, 1, 0, 0, 0), dt(2024, 2, 29, 23, 59, 59)),
                (dt(2024, 3, 1, 0, 0, 0), dt(2024, 3, 10, 12, 0, 0)),
            ]
        );
    }

    #[test]
    fn non_leap_february() {
        let r = segmentar(dt(2023, 2, 1, 0, 0, 0), dt(2023, 3, 31, 23, 59, 59));
        assert_eq!(r[0].1, dt(2023, 2, 28, 23, 59, 59));
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn cross_year_annual_segments() {
        let r = segmentar(dt(2022, 6, 1, 0, 0, 0), dt(2024, 2, 1, 0, 0, 0));
        assert_eq!(
            r,
            vec![
                (dt(2022, 6, 1, 0, 0, 0), dt(2022, 12, 31, 23, 59, 59)),
                (dt(2023, 1, 1, 0, 0, 0), dt(2023, 12, 31, 23, 59, 59)),
                (dt(2024, 1, 1, 0, 0, 0), dt(2024, 2, 1, 0, 0, 0)),
            ]
        );
    }

    #[test]
    fn december_to_january_boundary() {
        let r = segmentar(dt(2023, 12, 31, 0, 0, 0), dt(2024, 1, 1, 0, 0, 0));
        assert_eq!(r.len(), 2);
        assert_eq!(r[1].0, dt(2024, 1, 1, 0, 0, 0));
    }

    #[test]
    fn reversed_is_empty_and_full_month_boundary() {
        assert!(segmentar(dt(2024, 2, 1, 0, 0, 0), dt(2024, 1, 1, 0, 0, 0)).is_empty());
        let r = segmentar(dt(2024, 1, 1, 0, 0, 0), dt(2024, 2, 29, 23, 59, 59));
        assert_eq!(r.len(), 2);
        assert_eq!(r[1].1, dt(2024, 2, 29, 23, 59, 59));
    }
}
