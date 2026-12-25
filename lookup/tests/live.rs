//! Asks the real services, to notice when their answers change. Needs a connection, so it only runs
//! when asked for: `cargo test -p music_lookup --test live -- --ignored --nocapture`

use std::time::Duration;

use music_core::MissingInfo;
use music_lookup::{Error, Internet, Services, Song, Web};

const ALL: MissingInfo = MissingInfo {
    title: true,
    artist: true,
    album: true,
    album_artist: true,
    year: true,
    track_no: true,
    cover: true,
    lyrics: true,
};

/// Name of the file, its folders, its length in seconds, and the title and artist that must come out.
type Case = (&'static str, &'static [&'static str], u64, Option<(&'static str, &'static str)>);

const CASES: &[Case] = &[
    ("Queen - Bohemian Rhapsody (Official Video Remastered)", &[], 355, Some(("Bohemian Rhapsody", "Queen"))),
    ("queen_-_bohemian_rhapsody", &[], 355, Some(("Bohemian Rhapsody", "Queen"))),
    (
        "03. Metallica - Nothing Else Matters 320kbps",
        &["Downloads"],
        388,
        Some(("Nothing Else Matters", "Metallica")),
    ),
    (
        "08 Nothing Else Matters",
        &["Metallica", "Metallica"],
        388,
        Some(("Nothing Else Matters", "Metallica")),
    ),
    ("50 Cent - In Da Club", &[], 193, Some(("In da Club", "50 Cent"))),
    ("Щурците - Две следи", &[], 258, Some(("Две следи", "Щурците"))),
    ("Shturcite - Dve sledi", &[], 258, Some(("Две следи", "Щурците"))),
    ("signal_-_mozhe_bi", &[], 210, Some(("Може би", "Сигнал"))),
    ("Lili Ivanova - Vetrove", &[], 280, Some(("Ветрове", "Лили Иванова"))),
    ("FSB - Visoko 320kbps", &[], 370, Some(("Високо", "ФСБ"))),
    ("Azis - Kato skitnica (Official Video)", &[], 224, Some(("Като скитница", "Азис"))),
    ("Ъпсурт - 3 в 1", &[], 0, None),
    ("Track 07", &["New Folder"], 200, None),
];

#[test]
#[ignore]
fn the_services_still_answer_as_expected() {
    let services = Services::new(Box::new(Internet::new("live-test")));
    let (mut wrong, mut covers) = (Vec::new(), 0);
    for (file_name, folders, seconds, expected) in CASES {
        let song = Song {
            file_name: file_name.to_string(),
            folders: folders.iter().map(|f| f.to_string()).collect(),
            duration: Duration::from_secs(*seconds),
            ..Song::default()
        };
        println!("\n{file_name}");
        // The machines that run this share their address with others, who may have used up our turn.
        let found = match services.look_up(&song, &ALL) {
            Err(Error::Busy(host)) => {
                println!("  {host} is busy");
                continue;
            }
            found => found.unwrap(),
        };
        if let Some(found) = &found {
            covers += usize::from(found.cover.is_some());
            let mut fill = found.fill.clone();
            // Only its first line, because the words belong to others.
            fill.lyrics = fill.lyrics.map(|l| format!("{} lines, starts {:.10}", l.lines().count(), l));
            println!("  {fill:?}\n  cover: {:?} bytes", found.cover.as_ref().map(Vec::len));
        } else {
            println!("  nothing");
        }
        if let Some((title, artist)) = expected {
            let fill = found.as_ref().map(|f| &f.fill);
            let name = fill.map(|f| (f.title.as_deref().unwrap_or(""), f.artist.as_deref().unwrap_or("")));
            if name != Some((*title, *artist)) || !fill.is_some_and(|f| f.sure) {
                wrong.push(format!("{file_name}: {name:?}"));
            }
        }
    }
    assert!(wrong.is_empty() && covers > 0, "{covers} covers, {wrong:#?}");
}

/// For a look at the form of the answers. Set `LOOKUP_URL` to the addresses, one per line.
#[test]
#[ignore]
fn show_raw_answers() {
    let web = Internet::new("live-test");
    for url in std::env::var("LOOKUP_URL").unwrap_or_default().lines() {
        let answer = match web.get(url) {
            Ok(answer) => answer.unwrap_or_default(),
            Err(error) => error.to_string().into_bytes(),
        };
        println!("{url}\n{}\n", String::from_utf8_lossy(&answer[..answer.len().min(3500)]));
    }
}
