//! Understands what is typed when saving a clip: how much to keep, `#tags` and the title.
//! Rules only, so it is instant and explains itself: every part it took is given back as a range
//! of the text, to be coloured in the input.
use std::ops::Range;

use crate::lang::{self, Lang};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Parsed {
    pub secs: Option<f64>,
    /// The bytes that say how long.
    pub length: Vec<Range<usize>>,
    pub tags: Vec<(String, Range<usize>)>,
    /// What is left, as the clip's title.
    pub title: String,
}

struct Word<'a> {
    text: String,
    raw: &'a str,
    at: Range<usize>,
}

fn words(input: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, ch) in input.char_indices().chain([(input.len(), ' ')]) {
        // A dot, comma or colon inside a number belongs to it.
        let inner = matches!(ch, '.' | ',' | ':')
            && input[..i].ends_with(|c: char| c.is_ascii_digit())
            && input[i + 1..].starts_with(|c: char| c.is_ascii_digit());
        if ch.is_alphanumeric() || matches!(ch, '#' | '_' | '-') || inner {
            start.get_or_insert(i);
        } else if let Some(s) = start.take() {
            out.push(Word { text: plain(&input[s..i]), raw: &input[s..i], at: s..i });
        }
    }
    out
}

/// `word` as it is compared: in lower case and without what is often left out when typing fast.
fn plain(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    for c in word.to_lowercase().chars() {
        match c {
            'ё' => out.push('е'),
            'á' | 'ã' | 'ä' => out.push('a'),
            'é' | 'ê' => out.push('e'),
            'í' => out.push('i'),
            'ó' | 'õ' | 'ö' => out.push('o'),
            'ú' | 'ü' => out.push('u'),
            'ß' => out.push_str("ss"),
            c => out.push(c),
        }
    }
    out
}

/// Seconds in one unit named by `word`. `glued` is for a unit written right after its number,
/// where one letter is enough: "30с" is a length, "2 с другом" is not. Words of all languages are
/// understood at once, whichever Clipper speaks.
fn unit(word: &str, glued: bool) -> Option<f64> {
    match word {
        "сек" | "секунд" | "секунда" | "секунды" | "секунду" | "секундочек" => Some(1.0),
        "sec" | "secs" | "second" | "seconds" | "seg" | "segs" | "segundo" | "segundos" | "sek" | "sekunde" | "sekunden" => Some(1.0),
        "мин" | "минут" | "минута" | "минуты" | "минуту" | "минутки" | "минутку" | "минуток" => Some(60.0),
        "min" | "mins" | "minute" | "minutes" | "minuto" | "minutos" | "minuten" => Some(60.0),
        "с" | "s" if glued => Some(1.0),
        "м" | "m" if glued => Some(60.0),
        _ => None,
    }
}

fn number(word: &str) -> Option<f64> {
    if word.starts_with(|c: char| c.is_ascii_digit()) {
        return word.replace(',', ".").parse().ok();
    }
    Some(match word {
        "один" | "одну" | "одна" | "one" | "a" | "un" | "una" | "um" | "uma" | "ein" | "eine" | "einer" | "einen" => 1.0,
        "два" | "две" | "two" | "пара" | "пару" | "dos" | "dois" | "duas" | "zwei" => 2.0,
        "три" | "three" | "tres" | "drei" => 3.0,
        "четыре" | "four" | "cuatro" | "quatro" | "vier" => 4.0,
        "пять" | "five" | "cinco" | "funf" => 5.0,
        "шесть" | "six" | "seis" | "sechs" => 6.0,
        "семь" | "seven" | "siete" | "sete" | "sieben" => 7.0,
        "восемь" | "eight" | "ocho" | "oito" | "acht" => 8.0,
        "девять" | "nine" | "nueve" | "nove" | "neun" => 9.0,
        "десять" | "ten" | "diez" | "dez" | "zehn" => 10.0,
        "пятнадцать" | "fifteen" | "quince" | "quinze" | "funfzehn" => 15.0,
        "двадцать" | "twenty" | "veinte" | "vinte" | "zwanzig" => 20.0,
        "тридцать" | "thirty" | "treinta" | "trinta" | "dreissig" => 30.0,
        "сорок" | "forty" | "cuarenta" | "quarenta" | "vierzig" => 40.0,
        "пятьдесят" | "fifty" | "cincuenta" | "cinquenta" | "funfzig" => 50.0,
        "полторы" | "полтора" | "anderthalb" | "eineinhalb" => 1.5,
        // "veinticinco", "fünfundzwanzig" and "zweieinhalb" are one word.
        _ => {
            if let Some(ones) = word.strip_prefix("veinti") {
                return number(ones).filter(|n| *n < 10.0).map(|n| 20.0 + n);
            }
            if let Some(whole) = word.strip_suffix("einhalb") {
                return number(whole).filter(|n| *n < 10.0).map(|n| n + 0.5);
            }
            let (ones, tens) = word.split_once("und")?;
            let (ones, tens) = (number(ones)?, number(tens)?);
            return (ones < 10.0 && tens >= 20.0).then_some(ones + tens);
        }
    })
}

fn is_lead(word: &str) -> bool {
    matches!(word, "последние" | "последних" | "последнюю" | "последняя" | "последний" | "last")
        || matches!(word, "ultimo" | "ultimos" | "ultima" | "ultimas" | "letzte" | "letzten" | "letzter" | "letztes")
}

/// Goes before "last", and with it.
fn is_article(word: &str) -> bool {
    matches!(word, "the" | "el" | "la" | "los" | "las" | "en" | "o" | "os" | "a" | "as" | "nos" | "nas" | "die" | "der" | "den" | "in")
}

fn is_and(word: &str) -> bool {
    matches!(word, "и" | "and" | "y" | "e" | "und")
}

/// What a length written anew in place of `old` begins with, in the language of `old`.
pub fn lead_for(old: &str) -> &'static str {
    let old = plain(old);
    let has = |parts: &[&str]| parts.iter().any(|p| old.contains(p));
    if old.contains(|c| ('а'..='я').contains(&c)) {
        "последние"
    } else if has(&["ultim", "seg", "minuto"]) {
        "últimos"
    } else if has(&["letzt", "sek", "minuten"]) {
        "letzte"
    } else if has(&["last", "sec", "minute"]) {
        "last"
    } else {
        match lang::current() {
            Lang::En => "last",
            Lang::Ru => "последние",
            Lang::Es | Lang::Pt => "últimos",
            Lang::De => "letzte",
        }
    }
}

/// A length starting at `w[0]`: its seconds and how many words it takes.
fn length_at(w: &[Word<'_>], led: bool) -> Option<(f64, usize)> {
    let first = w.first()?.text.as_str();
    let word = |i: usize| w.get(i).map_or("", |w| w.text.as_str());
    let is_half = |word: &str| matches!(word, "medio" | "media" | "meio" | "meia" | "halbe" | "halben");
    match first {
        "полминуты" | "полминутки" => return Some((30.0, 1)),
        "минуту" | "минутку" => return Some((60.0, 1)),
        // "minuto y medio"
        "minuto" if is_and(word(1)) && is_half(word(2)) => return Some((90.0, 3)),
        "минута" | "minute" | "minuto" if led => return Some((60.0, 1)),
        "half" if word(1) == "a" && word(2) == "minute" => return Some((30.0, 3)),
        half if is_half(half) && matches!(word(1), "minuto" | "minute") => return Some((30.0, 2)),
        _ => {}
    }
    // "30с", "2.5min"
    let digits = first.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',');
    if let Some(end) = digits.filter(|&end| end > 0)
        && let (Some(n), Some(u)) = (number(&first[..end]), unit(&first[end..], true))
    {
        return Some((n * u, 1));
    }
    let n = number(first)?;
    // "eine halbe Minute"
    if n == 1.0 && is_half(word(1)) && matches!(word(2), "minuto" | "minute") {
        return Some((30.0, 3));
    }
    // "a couple of minutes", "un par de minutos", "ein paar Minuten"
    if n == 1.0 && matches!(word(1), "couple" | "par" | "paar") {
        let of = usize::from(matches!(word(2), "of" | "de"));
        return unit(word(2 + of), false).map(|u| (2.0 * u, 3 + of));
    }
    if word(1) == "с" && word(2) == "половиной"
        && let Some(u) = unit(word(3), false)
    {
        return Some(((n + 0.5) * u, 4));
    }
    // "two and a half minutes"
    if word(1) == "and" && word(2) == "a" && word(3) == "half"
        && let Some(u) = unit(word(4), false)
    {
        return Some(((n + 0.5) * u, 5));
    }
    // "двадцать пять секунд", "treinta y cinco segundos"
    if n >= 20.0 && !first.starts_with(|c: char| c.is_ascii_digit()) {
        let and = usize::from(is_and(word(1)));
        if let (Some(m), Some(u)) = (number(word(1 + and)).filter(|m| *m < 10.0), unit(word(2 + and), false)) {
            return Some(((n + m) * u, 3 + and));
        }
    }
    let u = unit(word(1), false)?;
    // "dos minutos y medio", "a minute and a half"
    if is_and(word(2)) && is_half(word(3)) {
        return Some(((n + 0.5) * u, 4));
    }
    if word(2) == "and" && word(3) == "a" && word(4) == "half" {
        return Some(((n + 0.5) * u, 5));
    }
    Some((n * u, 2))
}

/// "2:30". Only taken with "последние" before it or on its own, as it may well be a score.
fn clock(word: &str) -> Option<f64> {
    let (m, s) = word.split_once(':')?;
    let (m, s): (f64, f64) = (m.parse().ok()?, s.parse().ok().filter(|_| s.len() == 2)?);
    (s < 60.0).then_some(m * 60.0 + s)
}

pub fn parse(input: &str) -> Parsed {
    let words = words(input);
    let mut out = Parsed::default();
    let mut used = vec![false; words.len()];
    for (i, w) in words.iter().enumerate() {
        let tag = w.raw.strip_prefix('#').map(|t| t.trim_matches(['#', '-']));
        if let Some(tag) = tag.filter(|t| !t.is_empty()) {
            used[i] = true;
            if !out.tags.iter().any(|(t, _)| *t == tag.to_lowercase()) {
                out.tags.push((tag.to_lowercase(), w.at.clone()));
            }
        }
    }
    let plain = used.iter().filter(|u| !**u).count();
    let mut i = 0;
    while i < words.len() {
        if used[i] {
            i += 1;
            continue;
        }
        let led = i > 0 && is_lead(&words[i - 1].text);
        let whole = clock(&words[i].text).filter(|_| led || plain == 1).map(|secs| (secs, 1));
        if let Some((mut secs, mut count)) = whole.or_else(|| length_at(&words[i..], led)).filter(|(s, _)| *s > 0.0) {
            // "1 минута 20 секунд"
            if whole.is_none() && secs >= 60.0 {
                let and = usize::from(words.get(i + count).is_some_and(|w| is_and(&w.text)));
                if let Some((more, n)) = length_at(&words[i + count + and..], false).filter(|(s, _)| *s < 60.0) {
                    secs += more;
                    count += and + n;
                }
            }
            let mut start = i;
            while start > 0 && !used[start - 1] {
                let (word, next) = (words[start - 1].text.as_str(), words[start].text.as_str());
                let asks = matches!(word, "за" | "the" | "сохрани" | "save" | "guarda" | "guardar" | "salva" | "salvar" | "salve" | "speichere" | "speichern");
                // Without "last" an article may well end the title.
                if !(is_lead(word) || asks || is_article(word) && start < i && (is_lead(next) || is_article(next))) {
                    break;
                }
                start -= 1;
            }
            used[start..i + count].fill(true);
            out.secs = Some(secs);
            out.length.push(words[start].at.start..words[i + count - 1].at.end);
            break;
        }
        i += 1;
    }
    // The title is the text without the parts above, keeping its own punctuation.
    let mut cuts: Vec<Range<usize>> = out.length.clone();
    cuts.extend(words.iter().filter(|w| w.raw.starts_with('#') && w.raw.len() > 1).map(|w| w.at.clone()));
    cuts.sort_by_key(|r| r.start);
    let (mut title, mut at) = (String::new(), 0);
    for cut in cuts {
        title.push_str(&input[at..cut.start]);
        title.push(' ');
        at = cut.end;
    }
    title.push_str(&input[at..]);
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    out.title = title.trim_matches([' ', ',', ';', '-', '–', '—', '.', ':']).to_owned();
    out
}

/// `3:05`
pub fn clock_text(secs: f64) -> String {
    let s = secs.round().max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// `3:05.250`
pub fn exact_text(secs: f64) -> String {
    let ms = (secs * 1000.0).round().max(0.0) as u64;
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_lengths_have_milliseconds() {
        assert_eq!([301.4333, 59.9996, 5.05, 0.0].map(exact_text), ["5:01.433", "1:00.000", "0:05.050", "0:00.000"]);
    }

    #[test]
    fn lengths() {
        for (text, secs) in [
            ("3 минуты", 180.0),
            ("последние 3 минуты", 180.0),
            ("три минуты", 180.0),
            ("3мин", 180.0),
            ("30с", 30.0),
            ("30 сек", 30.0),
            ("полторы минуты", 90.0),
            ("полминуты", 30.0),
            ("минуту", 60.0),
            ("последняя минута", 60.0),
            ("пару минут", 120.0),
            ("2,5 минуты", 150.0),
            ("две с половиной минуты", 150.0),
            ("1 минута 20 секунд", 80.0),
            ("минуту и 20 секунд", 80.0),
            ("двадцать пять секунд", 25.0),
            ("2:30", 150.0),
            ("эйс последние 2:30", 150.0),
            ("last 2 minutes", 120.0),
            ("half a minute", 30.0),
            ("ТРИ МИНУТЫ", 180.0),
            ("two and a half minutes", 150.0),
            ("a couple of minutes", 120.0),
            ("los últimos 3 minutos", 180.0),
            ("ultimos 2 minutos", 120.0),
            ("medio minuto", 30.0),
            ("minuto y medio", 90.0),
            ("dos minutos y medio", 150.0),
            ("un par de minutos", 120.0),
            ("treinta y cinco segundos", 35.0),
            ("veintidós segundos", 22.0),
            ("1 minuto y 20 segundos", 80.0),
            ("45seg", 45.0),
            ("os últimos três minutos", 180.0),
            ("um minuto e meio", 90.0),
            ("meio minuto", 30.0),
            ("vinte e cinco segundos", 25.0),
            ("duas minutos", 120.0),
            ("die letzten 3 Minuten", 180.0),
            ("letzte Minute", 60.0),
            ("eine halbe Minute", 30.0),
            ("anderthalb Minuten", 90.0),
            ("zweieinhalb Minuten", 150.0),
            ("fünfundzwanzig Sekunden", 25.0),
            ("dreißig Sekunden", 30.0),
            ("eine Minute und 20 Sekunden", 80.0),
        ] {
            assert_eq!(parse(text).secs, Some(secs), "{text}");
        }
    }

    #[test]
    fn not_lengths() {
        for text in ["клатч 1в4", "2 с другом", "счёт 13:11", "Lethal Company", "последняя надежда", "топ 3", "0 секунд", "100 монет", "", "#30с", "#", "2 a 1", "und", "Los dos", "y medio", "Stunde", "eine Halbe"] {
            assert_eq!(parse(text).secs, None, "{text}");
        }
    }

    #[test]
    fn everything_together() {
        let text = "Клатч 1в4, последние 3 минуты #ace #Смешное #ace";
        let p = parse(text);
        assert_eq!(p.title, "Клатч 1в4");
        assert_eq!(p.secs, Some(180.0));
        assert_eq!(&text[p.length[0].clone()], "последние 3 минуты");
        assert_eq!(p.tags.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["ace", "смешное"]);
        assert_eq!(&text[p.tags[1].1.clone()], "#Смешное");
    }

    #[test]
    fn examples_of_the_readme() {
        for (text, title, tag) in [
            ("fell down the stairs last 3 minutes #funny", "fell down the stairs", "funny"),
            ("упал с лестницы последние 3 минуты #смешное", "упал с лестницы", "смешное"),
        ] {
            let p = parse(text);
            assert_eq!((p.title.as_str(), p.secs, p.tags[0].0.as_str()), (title, Some(180.0), tag));
        }
    }

    #[test]
    fn title_around_the_length() {
        assert_eq!(parse("упал 30 сек в яму").title, "упал в яму");
        assert_eq!(parse("3 минуты").title, "");
        assert_eq!(["Clutch en los últimos 2 minutos", "Vou pra lá 30 segundos", "Sieg in den letzten 2 Minuten"].map(|t| parse(t).title), ["Clutch", "Vou pra lá", "Sieg"]);
        assert_eq!(["3 минуты", "2 minutes", "2 minutos", "2 Minuten", "2:30"].map(lead_for), ["последние", "last", "últimos", "letzte", "последние"]);
        assert!(["последние", "last", "últimos", "letzte"].iter().all(|l| parse(&format!("x {l} 1:45")).secs == Some(105.0)));
    }
}
