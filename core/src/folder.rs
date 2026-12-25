//! The songs next to a file, for files that are opened from outside the library.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use crate::tags;
use crate::text::fold;

/// The songs in the folder of `file`, in the order in which file managers list them, and where
/// `file` is among them. Reads names only, so it is fast even in a large folder.
pub fn songs_in_folder_of(file: &Path) -> (Vec<PathBuf>, usize) {
    // Written the way the library does it, which finds its tracks by their exact path.
    let file = &std::path::absolute(file).unwrap_or_else(|_| file.to_owned());
    let entries = file.parent().and_then(|folder| std::fs::read_dir(folder).ok());
    let mut songs: Vec<PathBuf> = entries
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_dir()))
        // macOS leaves a file like "._Song.mp3" next to every song on a USB stick.
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with("._"))
        .map(|entry| entry.path())
        .filter(|path| tags::is_audio(path))
        .collect();
    // Also if its name does not look like a song. The user knows better.
    if !songs.iter().any(|song| song == file) {
        songs.push(file.to_owned());
    }
    songs.sort_by_cached_key(|song| {
        let name = song.file_name().unwrap_or_default().to_string_lossy().into_owned();
        (NaturalOrder(fold(&name)), name)
    });
    let index = songs.iter().position(|song| song == file).unwrap_or(0);
    (songs, index)
}

/// Orders names by the numbers in them, so that "2" comes before "10". Punctuation comes first,
/// then numbers, then letters.
#[derive(PartialEq, Eq)]
pub(crate) struct NaturalOrder(pub String);

impl Ord for NaturalOrder {
    fn cmp(&self, other: &Self) -> Ordering {
        let (mut a, mut b) = (self.0.as_str(), other.0.as_str());
        loop {
            let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) else {
                return a.len().cmp(&b.len());
            };
            let order = if x.is_ascii_digit() && y.is_ascii_digit() {
                let (x, y) = (take_number(&mut a), take_number(&mut b));
                // Without leading zeros, the longer number is the larger one.
                x.len().cmp(&y.len()).then(x.cmp(y))
            } else {
                a = &a[x.len_utf8()..];
                b = &b[y.len_utf8()..];
                let group = |c: char| (c.is_alphanumeric(), !c.is_ascii_digit());
                group(x).cmp(&group(y)).then(x.cmp(&y))
            };
            if order.is_ne() {
                return order;
            }
        }
    }
}

impl PartialOrd for NaturalOrder {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Cuts the number off the start of `text` and returns it without leading zeros.
fn take_number<'a>(text: &mut &'a str) -> &'a str {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let (number, rest) = text.split_at(end);
    *text = rest;
    number.trim_start_matches('0')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(names: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        names.iter().for_each(|name| std::fs::write(dir.path().join(name), "").unwrap());
        dir
    }

    fn names(songs: &[PathBuf]) -> Vec<&str> {
        songs.iter().map(|song| song.file_name().unwrap().to_str().unwrap()).collect()
    }

    #[test]
    fn songs_are_in_the_order_of_a_file_manager() {
        let expected = [
            "(Intro).mp3",
            "_x.mp3",
            "1 One.mp3",
            "02 Two.FLAC",
            "2 Two.mp3",
            "10 Ten.mp3",
            "alpha.mp3",
            "Bravo 9.mp3",
            "bravo 10.mp3",
            "Émigré.ogg",
            "Zulu.mp3",
            "Песен.mp3",
        ];
        let mut shuffled = expected;
        shuffled.reverse();
        let dir = folder(&shuffled);
        let (songs, index) = songs_in_folder_of(&dir.path().join("10 Ten.mp3"));
        assert_eq!(names(&songs), expected);
        assert_eq!(index, 5);
    }

    #[test]
    fn only_songs_come_along_but_the_opened_file_always_does() {
        let dir = folder(&["a.mp3", "._a.mp3", "cover.jpg", "b.wma", "c.wma"]);
        std::fs::create_dir(dir.path().join("folder.mp3")).unwrap();
        let (songs, index) = songs_in_folder_of(&dir.path().join("b.wma"));
        assert_eq!(names(&songs), ["a.mp3", "b.wma"]);
        assert_eq!(index, 1);
    }

    #[test]
    fn a_file_in_a_missing_folder_stands_alone() {
        let file = std::path::absolute("/no such folder/a.mp3").unwrap();
        assert_eq!(songs_in_folder_of(&file), (vec![file], 0));
    }

    #[test]
    fn songs_have_the_same_path_however_the_file_was_written() {
        let dir = folder(&["a.mp3", "b.mp3"]);
        let expected = ["a.mp3", "b.mp3"].map(|name| dir.path().join(name).into_os_string());
        // Windows takes both slashes.
        let folder = dir.path().to_str().unwrap().replace('\\', "/");
        for file in [format!("{folder}/b.mp3"), format!("{folder}/./b.mp3")] {
            let (songs, index) = songs_in_folder_of(Path::new(&file));
            // As text, because a comparison of paths overlooks such differences.
            assert_eq!(songs.into_iter().map(PathBuf::into_os_string).collect::<Vec<_>>(), expected);
            assert_eq!(index, 1);
        }
    }
}
