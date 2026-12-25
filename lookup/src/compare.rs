//! Tells whether two names mean the same, although people write them differently.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// How alike two names are, from 0 to 1. Case, accents, punctuation, guests ("feat.") and the
/// alphabet do not matter: "Щурците" is the same as "Shturtsite".
pub fn alike(a: &str, b: &str) -> f64 {
    let (a, b) = (key(a), key(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    1.0 - distance(&a, &b) as f64 / a.len().max(b.len()) as f64
}

/// Whether one artist is named in the other, as in "Azis & Malina".
pub fn alike_artist(ours: &str, theirs: &str) -> f64 {
    let whole = alike(ours, theirs);
    let parts = |text: &str| -> Vec<String> {
        let text = text.to_lowercase().replace(" и ", ";").replace(" and ", ";").replace(" x ", ";");
        let parts = text.split([';', ',', '&', '/', '+']).map(str::trim).filter(|p| !p.is_empty());
        parts.map(str::to_owned).collect()
    };
    let (ours, theirs) = (parts(ours), parts(theirs));
    if ours.len() < 2 && theirs.len() < 2 {
        return whole;
    }
    let shared = ours.iter().flat_map(|a| theirs.iter().map(move |b| alike(a, b))).fold(0.0, f64::max);
    whole.max(shared * 0.95)
}

/// The version of a song that its name speaks of. A live recording is not the one from the album.
pub fn versions(name: &str) -> Vec<&'static str> {
    const VERSIONS: &[(&str, &[&str])] = &[
        ("live", &["live", "на живо", "концерт"]),
        ("remix", &["remix", "rmx", "mix", "ремикс", "микс", "bootleg", "mashup"]),
        ("acoustic", &["acoustic", "unplugged", "акустична", "акустично"]),
        ("karaoke", &["karaoke", "караоке", "instrumental", "инструментал"]),
        ("demo", &["demo", "демо"]),
        ("slowed", &["slowed", "sped", "nightcore", "reverb"]),
    ];
    let name = format!(" {} ", words(&name.to_lowercase()));
    let named = |words: &[&str]| words.iter().any(|w| name.contains(&format!(" {w} ")));
    VERSIONS.iter().filter(|(_, words)| named(words)).map(|(version, _)| *version).collect()
}

fn words(text: &str) -> String {
    let spaced: String = text.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn key(name: &str) -> String {
    let latin: String = without_guests(&name.to_lowercase()).chars().map(Latin::of).collect();
    let plain: String =
        latin.nfkd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect();
    // Bulgarians write ц as "ts" and as "c".
    let plain = plain.replace(['\'', '’', '`'], "").replace('&', " and ").replace("ts", "c");
    let words = words(&plain);
    let words: Vec<&str> = words.split(' ').filter(|w| !matches!(*w, "the" | "and" | "i")).collect();
    // Nothing but such words is a name too.
    if words.is_empty() { plain.trim().to_owned() } else { words.concat() }
}

/// Cuts off "feat. Somebody", with or without brackets.
fn without_guests(name: &str) -> String {
    let marks = [" feat.", " feat ", " ft.", " ft ", " featuring ", "(feat", "(ft", "[feat", "[ft"];
    let end = marks.iter().filter_map(|mark| name.find(mark)).min();
    match end {
        Some(end) if end > 0 => name[..end].to_owned(),
        _ => name.to_owned(),
    }
}

/// Cyrillic in Latin letters, the way Bulgaria writes its names.
struct Latin;

impl Latin {
    fn of(c: char) -> String {
        let latin = match c {
            'а' => "a",
            'б' => "b",
            'в' => "v",
            'г' => "g",
            'д' => "d",
            'е' | 'э' => "e",
            'ж' => "zh",
            'з' => "z",
            'и' | 'й' | 'ы' | 'і' => "i",
            'к' => "k",
            'л' => "l",
            'м' => "m",
            'н' => "n",
            'о' => "o",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'у' => "u",
            'ф' => "f",
            'х' => "h",
            'ц' => "ts",
            'ч' => "ch",
            'ш' => "sh",
            'щ' => "sht",
            'ъ' => "a",
            'ь' => "",
            'ю' => "yu",
            'я' => "ya",
            'ё' => "yo",
            _ => return c.to_string(),
        };
        latin.to_owned()
    }
}

/// The number of letters to change, add or remove to make one from the other.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let change = diagonal + usize::from(x != y);
            diagonal = row[j + 1];
            row[j + 1] = change.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spelling_does_not_matter() {
        for (a, b) in [
            ("Щурците", "SHTURTSITE"),
            ("Две следи", "Dve sledi"),
            ("Щурците", "Shturcite"),
            ("Beyoncé", "beyonce"),
            ("Don't Stop", "Dont stop"),
            ("The Beatles", "Beatles"),
            ("Simon & Garfunkel", "Simon and Garfunkel"),
            ("Hop (feat. Somebody)", "Хоп"),
            ("The The", "the the"),
        ] {
            assert_eq!(alike(a, b), 1.0, "{a} / {b}");
        }
        assert!(alike("Щурците", "Shturcitee") > 0.8);
        assert!(alike("Тангра", "Сигнал") < 0.5);
        assert_eq!(alike("", ""), 0.0);
    }

    #[test]
    fn one_of_several_artists_is_enough() {
        assert!(alike_artist("Азис", "Азис и Малина") > 0.9);
        assert!(alike_artist("Malina, Azis", "Азис & Малина") > 0.9);
        assert!(alike_artist("Lili Ivanova", "Азис & Малина") < 0.5);
    }

    #[test]
    fn versions_are_told_apart() {
        assert_eq!(versions("Клетва (на живо)"), ["live"]);
        assert_eq!(versions("Hop - DJ Somebody Remix"), ["remix"]);
        assert!(versions("Alive").is_empty());
    }
}
