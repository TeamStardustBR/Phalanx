//! Textos curtos para a interface: tempo jogado e "há quanto tempo".

/// "menos de 1 min", "1 min", "1 h 30 min", "33 h".
pub fn playtime(secs: u64) -> String {
    if secs < 60 {
        return "menos de 1 min".to_string();
    }
    match (secs / 3600, (secs % 3600) / 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// "nunca jogado", "agora há pouco", "há 22 horas", "há 3 dias"… Um relógio que andou para trás
/// (`then` depois de `now`) vira "agora há pouco", nunca um tempo negativo.
pub fn ago(now: u64, then: Option<u64>) -> String {
    let Some(then) = then else {
        return "nunca jogado".to_string();
    };
    let d = now.saturating_sub(then);
    const MIN: u64 = 60;
    const HOUR: u64 = 3600;
    const DAY: u64 = 86_400;
    const MONTH: u64 = 30 * DAY;
    const YEAR: u64 = 365 * DAY;
    let (n, one, many) = match d {
        0..MIN => return "agora há pouco".to_string(),
        MIN..HOUR => (d / MIN, "minuto", "minutos"),
        HOUR..DAY => (d / HOUR, "hora", "horas"),
        DAY..MONTH => (d / DAY, "dia", "dias"),
        MONTH..YEAR => (d / MONTH, "mês", "meses"),
        _ => (d / YEAR, "ano", "anos"),
    };
    format!("há {n} {}", if n == 1 { one } else { many })
}

/// "684", "1,2 mil", "15,4 mi", "19,63 mi": no máximo 2 casas, sem zeros sobrando, vírgula decimal.
pub fn compact_count(n: u64) -> String {
    const UNITS: [(f64, &str); 3] = [(1_000.0, "mil"), (1_000_000.0, "mi"), (1_000_000_000.0, "bi")];
    if n < 1_000 {
        return n.to_string();
    }
    let mut i = match n {
        1_000..1_000_000 => 0,
        1_000_000..1_000_000_000 => 1,
        _ => 2,
    };
    // 999 999 arredonda para "1000 mil": nesse caso a unidade seguinte é a certa
    if i < 2 && (n as f64 / UNITS[i].0 * 100.0).round() >= 100_000.0 {
        i += 1;
    }
    let text = format!("{:.2}", n as f64 / UNITS[i].0);
    format!("{} {}", text.trim_end_matches('0').trim_end_matches('.').replace('.', ","), UNITS[i].1)
}

/// Dias desde 1970-01-01 para uma data do calendário gregoriano (algoritmo "days from civil").
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// RFC 3339 em UTC (`...Z` ou `+00:00`, com ou sem fração) para segundos Unix. Outro fuso, texto
/// estranho ou data antes de 1970: `None`.
pub fn iso_to_unix(s: &str) -> Option<u64> {
    let rest = s.strip_suffix('Z').or_else(|| s.strip_suffix("+00:00"))?;
    let (date, time) = rest.split_once('T')?;
    let time = time.split('.').next()?;
    let num = |p: &str| p.parse::<i64>().ok();
    let mut d = date.split('-');
    let (y, mo, da) = (num(d.next()?)?, num(d.next()?)?, num(d.next()?)?);
    let mut t = time.split(':');
    let (h, mi, se) = (num(t.next()?)?, num(t.next()?)?, num(t.next()?)?);
    if d.next().is_some() || t.next().is_some() || !(1..=12).contains(&mo) || !(1..=31).contains(&da) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    u64::try_from(days_from_civil(y, mo, da) * 86_400 + h * 3600 + mi * 60 + se).ok()
}

/// "Agora há pouco", "Há 3 dias", "Há 2 semanas", "Mês passado", "Há 11 meses"… `""` se a data não presta.
pub fn ago_iso(now: u64, iso: &str) -> String {
    let Some(then) = iso_to_unix(iso) else {
        return String::new();
    };
    const DAY: u64 = 86_400;
    let d = now.saturating_sub(then);
    let plural = |n: u64, one: &str, many: &str| format!("Há {n} {}", if n == 1 { one } else { many });
    match d {
        0..60 => "Agora há pouco".to_string(),
        60..3600 => plural(d / 60, "minuto", "minutos"),
        3600..DAY => plural(d / 3600, "hora", "horas"),
        DAY..604_800 => plural(d / DAY, "dia", "dias"),
        604_800..2_592_000 => plural(d / 604_800, "semana", "semanas"),
        2_592_000..5_184_000 => "Mês passado".to_string(),
        5_184_000..31_536_000 => plural(d / 2_592_000, "mês", "meses"),
        _ => plural(d / 31_536_000, "ano", "anos"),
    }
}

/// Botões da paginação (páginas de 1 a `pages`): `None` é "…". Sempre a primeira e a última, mais a
/// atual e uma de cada lado; um buraco de uma página só mostra a página em vez de "…".
pub fn page_links(current: usize, pages: usize) -> Vec<Option<usize>> {
    if pages <= 1 {
        return Vec::new();
    }
    let c = current.clamp(1, pages);
    let mut keep: Vec<usize> = vec![1, pages, c.saturating_sub(1).max(1), c, (c + 1).min(pages)];
    keep.sort_unstable();
    keep.dedup();
    let mut out = Vec::new();
    for (i, p) in keep.iter().enumerate() {
        if i > 0 {
            match p - keep[i - 1] {
                1 => {}
                2 => out.push(Some(p - 1)),
                _ => out.push(None),
            }
        }
        out.push(Some(*p));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playtime_formats() {
        assert_eq!(playtime(0), "menos de 1 min");
        assert_eq!(playtime(59), "menos de 1 min");
        assert_eq!(playtime(60), "1 min");
        assert_eq!(playtime(3599), "59 min");
        assert_eq!(playtime(3600), "1 h");
        assert_eq!(playtime(5400), "1 h 30 min");
        assert_eq!(playtime(33 * 3600), "33 h");
        assert!(!playtime(u64::MAX).is_empty());
    }

    #[test]
    fn ago_formats() {
        let now = 100_000_000;
        assert_eq!(ago(now, None), "nunca jogado");
        assert_eq!(ago(now, Some(now - 10)), "agora há pouco");
        assert_eq!(ago(now, Some(now - 60)), "há 1 minuto");
        assert_eq!(ago(now, Some(now - 5 * 60)), "há 5 minutos");
        assert_eq!(ago(now, Some(now - 3600)), "há 1 hora");
        assert_eq!(ago(now, Some(now - 22 * 3600)), "há 22 horas");
        assert_eq!(ago(now, Some(now - 86_400)), "há 1 dia");
        assert_eq!(ago(now, Some(now - 3 * 86_400)), "há 3 dias");
        assert_eq!(ago(now, Some(now - 60 * 86_400)), "há 2 meses");
        assert_eq!(ago(now, Some(now - 400 * 86_400)), "há 1 ano");
    }

    #[test]
    fn ago_clock_skew_never_negative() {
        assert_eq!(ago(1000, Some(5000)), "agora há pouco");
        assert_eq!(ago(0, Some(0)), "agora há pouco");
    }

    #[test]
    fn compact_count_examples() {
        assert_eq!(compact_count(0), "0");
        assert_eq!(compact_count(684), "684");
        assert_eq!(compact_count(1200), "1,2 mil");
        assert_eq!(compact_count(15_400_000), "15,4 mi");
        assert_eq!(compact_count(19_628_427), "19,63 mi");
        assert_eq!(compact_count(2_000_000_000), "2 bi");
        assert_eq!(compact_count(999_999), "1 mi", "arredondar não pode dar \"1000 mil\"");
        assert_eq!(compact_count(999_994), "999,99 mil");
    }

    #[test]
    fn iso_to_unix_known_value_and_garbage() {
        assert_eq!(iso_to_unix("1970-01-02T00:00:00Z"), Some(86_400));
        assert_eq!(iso_to_unix("2026-11-14T17:16:52.017772+00:00"), Some(1_794_676_612));
        assert_eq!(iso_to_unix("2026-11-14T17:16:52+03:00"), None);
        assert_eq!(iso_to_unix("1969-12-31T23:59:59Z"), None);
        assert_eq!(iso_to_unix("ontem"), None);
        assert_eq!(iso_to_unix(""), None);
    }

    #[test]
    fn ago_iso_weeks_months_and_future_clock() {
        let then = 1_794_676_612u64;
        let day = 86_400;
        assert_eq!(ago_iso(then + 14 * day, "2026-11-14T17:16:52Z"), "Há 2 semanas");
        assert_eq!(ago_iso(then + 3 * day, "2026-11-14T17:16:52Z"), "Há 3 dias");
        assert_eq!(ago_iso(then + 40 * day, "2026-11-14T17:16:52Z"), "Mês passado");
        assert_eq!(ago_iso(then + 330 * day, "2026-11-14T17:16:52Z"), "Há 11 meses");
        assert_eq!(ago_iso(then - 5, "2026-11-14T17:16:52Z"), "Agora há pouco");
        assert_eq!(ago_iso(then, "lixo"), "");
    }

    #[test]
    fn page_links_shapes() {
        let n = |v: &[usize]| v.iter().map(|x| Some(*x)).collect::<Vec<_>>();
        assert_eq!(page_links(1, 1), vec![]);
        assert_eq!(page_links(1, 0), vec![]);
        assert_eq!(page_links(1, 3), n(&[1, 2, 3]));
        assert_eq!(page_links(1, 967), vec![Some(1), Some(2), None, Some(967)]);
        assert_eq!(page_links(5, 10), vec![Some(1), None, Some(4), Some(5), Some(6), None, Some(10)]);
        assert_eq!(page_links(10, 10), vec![Some(1), None, Some(9), Some(10)]);
        assert_eq!(page_links(99, 5), vec![Some(1), None, Some(4), Some(5)]);
    }
}
