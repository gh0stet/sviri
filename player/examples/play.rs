//! A bare command line player, for trying the engine on real hardware.
//!
//! `cargo run -p music_player --example play -- <files or folders>`, then type commands.

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::time::Duration;

use music_player::*;

const EXTENSIONS: &[&str] = &[
    "aac", "aif", "aiff", "ape", "dff", "dsf", "flac", "m4a", "mka", "mp3", "mpc", "oga", "ogg", "opus",
    "tak", "tta", "wav", "wma", "wv",
];

const HELP: &str = "\
p            pause or resume        n / b        next / previous
s SECONDS    seek                   v 0-100      volume
g off|track|album  volume levelling r off|all|one  repeat
z            shuffle on or off      l            list the queue
o            list sound devices     o NUMBER [x] use a device, x for exclusive mode
i            where playback is      q            quit";

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut paths = Vec::new();
    for arg in std::env::args_os().skip(1) {
        collect(&std::path::absolute(arg)?, &mut paths);
    }
    if paths.is_empty() {
        println!("usage: play <files or folders>");
        return Ok(());
    }
    let (player, events) = Player::new(Config { app_name: Some("Music app".into()), ..Default::default() })?;
    std::thread::spawn(move || {
        for event in events {
            match event {
                Event::StatusChanged | Event::QueueChanged => {}
                Event::TrackStarted(item) => println!("> {}", item.path.display()),
                other => println!("  {other:?}"),
            }
        }
    });
    println!("{} tracks\n{HELP}", paths.len());
    player.play_all(paths, 0)?;

    for line in std::io::stdin().lock().lines() {
        match run(&player, &line?) {
            Ok(true) => {}
            Ok(false) => break,
            Err(error) => println!("{error}"),
        }
    }
    Ok(())
}

/// Runs one command. Returns false for quit.
fn run(player: &Player, line: &str) -> std::result::Result<bool, Box<dyn std::error::Error>> {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words[..] {
        ["p"] => player.toggle(),
        ["n"] => player.next(),
        ["b"] => player.previous(),
        ["s", to] => player.seek(Duration::try_from_secs_f64(to.parse()?)?),
        ["v", volume] => player.set_volume(volume.parse()?),
        ["g", mode @ ("off" | "track" | "album")] => player.set_replay_gain(ReplayGain {
            mode: match mode {
                "off" => GainMode::Off,
                "track" => GainMode::Track,
                _ => GainMode::Album,
            },
            ..Default::default()
        }),
        ["r", "off"] => player.set_repeat(Repeat::Off),
        ["r", "all"] => player.set_repeat(Repeat::All),
        ["r", "one"] => player.set_repeat(Repeat::One),
        ["z"] => player.set_shuffle(!player.status().shuffle),
        ["l"] => {
            let current = player.status().current.map(|item| item.id);
            for item in player.queue().iter() {
                let mark = if Some(item.id) == current { ">" } else { " " };
                println!("{mark} {}", item.path.display());
            }
        }
        ["o"] => {
            for (i, device) in player.devices().iter().enumerate() {
                println!("{i}: {}", device.name);
            }
        }
        ["o", number, ref rest @ ..] => match player.devices().get(number.parse::<usize>()?) {
            Some(device) => {
                player.set_output(Output { device: Some(device.id.clone()), exclusive: rest.contains(&"x") })
            }
            None => println!("no such device"),
        },
        ["i"] => println!("{:#?}", player.status()),
        ["q"] => return Ok(false),
        _ => println!("{HELP}"),
    }
    Ok(true)
}

/// Adds the music under `path`, sorted by path.
fn collect(path: &Path, found: &mut Vec<PathBuf>) {
    if let Ok(entries) = std::fs::read_dir(path) {
        let mut entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        entries.sort();
        entries.iter().for_each(|entry| collect(entry, found));
    } else if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|known| known.eq_ignore_ascii_case(e)))
    {
        found.push(path.to_owned());
    }
}
