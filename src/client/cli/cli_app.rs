use crate::client::cli::eval::{eval, help, parse_line};
use crate::client::core::playback_manager::PlaybackManager;
use crate::client::local_api_proxy::ApiProxy;
use log::debug;
use rustyline::error::ReadlineError;
use rustyline::DefaultEditor;

// use crate::core::playlist_manager::PlaylistManager;
// use crate::core::queue_manager::QueueManager;
// use crate::core::search_manager::SearchManager;
// use crate::core::status_manager::StatusManager;
// use crate::core::transaction_manager::TransactionManager;
// use clap::{Parser, Subcommand};

// #[derive(Parser)]
// #[clap(name = "spt")]
// #[command(about = "Spotify terminal application", version = "0.1")]

// pub struct Cli {
//     #[command(subcommand)]
//     pub command: Commands,
// }

// #[derive(Subcommand)]
// pub enum Commands {
//     Play,  // sets playback to play
//     Pause, // sets playback to pause
//     Previous {
//         n: Option<u8>, // if not None, skips to nth previous track (None = 1)
//     }, // skips to nth previous track
//     Next {
//         n: Option<u8>, // if not None, skips to nth next track (None = 1)
//     }, // skips to nth next track
//     Volume {
//         level: Option<u8>, // if not None, desired volume level
//     }, // sets volume to level or gets volume level
//     Device {
//         name: String,
//     }, // sets the playback device by name
//     User,  // gets information about the current user
//     Now {
//         h: Option<bool>, // if true, human readable (track name, artist, album)
//     }, // gets now playing information
//     Devices {
//         h: Option<bool>, // if true, human readable (device names)
//     }, // gets a list of available devices
//     Playlists {
//         uris: String,    // the URIs of the playlists
//         i: Option<bool>, // if true, internal representation (playlist/track IDs)
//         h: Option<bool>, // if true, human readable (playlist names, tracks)
//     }, // gets a list of playlists, shows tracks if URIs were provided
//     PlaylistAdd {
//         name: String, // the name of the playlist
//         uris: String, // the URIs of the tracks to add
//     }, // adds tracks to a playlist
//     PlaylistRemove {
//         name: String, // the name of the playlist
//         uris: String, // the URIs of the tracks to remove
//     }, // removes tracks from a playlist
//     PlaylistCreate {
//         name: String, // the name of the new playlist
//         uris: String, // the URIs of the tracks to add
//     }, // creates a new playlist with tracks
//     PlaylistDelete {
//         name: String, // the name of the playlist to delete
//     },
//     Search {
//         query: String,   // the search query
//         i: Option<bool>, // if true, internal representation (track IDs)
//         h: Option<bool>, // if true, human readable (track names, albums, artists)
//     },
//     Describe {
//         uris: String, // the URIs of the tracks to describe
//     }, // describes tracks by URIs
//     Filter {
//         query: String, // the filter query
//         uris: String,  // the URIs of the tracks to filter
//     },
//     Queue {
//         uris: Option<Vec<String>>, // if not None, queue tracks by URIs, show queue
//         h: Option<bool>,           // if true, human readable (track names, artists)
//     }, // queues tracks by URIs or shows the current queue
//     Recent {
//         n: Option<u8>,   // if not None, number of recent tracks to show (None = 20)
//         h: Option<bool>, // if true, human readable (track names, artists)
//     }, // gets recent history
// }

// pub async fn run_cli(api_proxy: &mut ApiProxy) {
//     let cli = Cli::parse();

//     let mut playback_manager = PlaybackManager::new(api_proxy);
//     // let mut queue_manager = QueueManager::new();
//     // let mut status_manager = StatusManager::new();
//     // let mut search_manager = SearchManager::new();
//     // let mut playlist_manager = PlaylistManager::new();
//     // let mut transaction_manager = TransactionManager::new();
//     //
//     let mut output: Option<String> = None;

//     match &cli.command {
//         // Playback Control
//         Commands::Play => {
//             output = playback_manager.play().await;
//         }
//         Commands::Pause => {
//             output = playback_manager.pause().await;
//         }
//         Commands::Next { n } => {
//             output = playback_manager.next(n.unwrap_or(1)).await;
//         }
//         Commands::Previous { n } => {
//             output = playback_manager.previous(n.unwrap_or(1)).await;
//         }
//         Commands::Volume { level } => {
//             if level.is_none() {
//                 output = playback_manager.get_volume().await;
//             } else {
//                 output = playback_manager.set_volume(level.unwrap()).await;
//             }
//         }
//         Commands::Device { name } => {
//             output = playback_manager.device(name).await;
//         }
//         Commands::Devices { h } => {
//             output = playback_manager.devices(h.unwrap_or(false)).await;
//         }
//         Commands::Now { h } => {
//             output = playback_manager.now(h.unwrap_or(false)).await;
//         }
//         Commands::Queue { uris, h } => {
//             if uris.is_none() {
//                 output = playback_manager.queue(h.unwrap_or(false)).await;
//             } else {
//                 output = playback_manager.queue_add(uris.to_owned().unwrap()).await;
//             }
//         }
//         Commands::Recent { n, h } => {
//             output = playback_manager
//                 .recent(n.unwrap_or(20), h.unwrap_or(false))
//                 .await;
//         }

//         // Status Information
//         Commands::User => {
//             //status_manager.user();
//         }

//         // Playlist Management
//         Commands::Playlists { uris, i, h } => {
//             // playlist_manager.playlists();
//         }
//         Commands::PlaylistAdd { name, uris } => {
//             //playlist_manager.playlist_add(name, uris);
//         }
//         Commands::PlaylistRemove { name, uris } => {
//             //playlist_manager.playlist_remove(name, uris);
//         }
//         Commands::PlaylistCreate { name, uris } => {
//             //playlist_manager.playlist_create(name, uris);
//         }
//         Commands::PlaylistDelete { name } => {
//             //playlist_manager.playlist_delete(name);
//         }

//         // Search
//         Commands::Search { query, i, h } => {
//             // search_manager.search(query);
//         }
//         Commands::Describe { uris } => {
//             // search_manager.describe(uris);
//         }
//         Commands::Filter { query, uris } => {
//             // search_manager.filter(query, uris);
//         }
//     }

//     if output.is_some() {
//         println!("{}", output.unwrap());
//     }
// }

// removes -v/--verbose from the program's arguments, true if it was there
pub fn take_verbose(args: &mut Vec<String>) -> bool {
    let before = args.len();
    args.retain(|a| a != "-v" && a != "--verbose");
    return args.len() < before;
}

// None if the line is not a help line. help is not an item command, so it never goes to
// the parser, and it needs no server
pub fn help_line(input: &str) -> Option<Result<String, String>> {
    let mut words = input.split_whitespace();
    if words.next() != Some("help") {
        return None;
    }
    return Some(match (words.next(), words.next()) {
        (topic, None) => help(topic),
        _ => Err("Error: help takes one command name".to_string()),
    });
}

// prints a help line's result, false on error
pub fn print_result(res: Result<String, String>) -> bool {
    match res {
        Ok(output) => {
            if !output.is_empty() {
                println!("{}", output);
            }
            return true;
        }
        Err(e) => {
            eprintln!("{}", e);
            return false;
        }
    }
}

// parses and runs one line
async fn run(api_proxy: &ApiProxy, input: String) -> Result<String, String> {
    debug!("Received command {}", input);

    if let Some(res) = help_line(&input) {
        return res;
    }

    let expr = parse_line(&input)?;

    debug!("Tokenized and parsed {:?}", expr);

    let outcome = eval(&PlaybackManager::new(api_proxy), &expr).await?;
    return Ok(outcome.text());
}

// runs one line and prints the result, false on error
async fn run_and_print(api_proxy: &ApiProxy, input: String) -> bool {
    return print_result(run(api_proxy, input).await);
}

// spt> prompt until exit/quit/ctrl-d, ctrl-c clears the line. history is in memory only
async fn console(api_proxy: &ApiProxy) -> Result<(), ReadlineError> {
    let mut editor = DefaultEditor::new()?;
    loop {
        let line = match editor.readline("spt> ") {
            Ok(line) => line,
            Err(ReadlineError::Interrupted) => continue,
            Err(ReadlineError::Eof) => return Ok(()),
            Err(e) => return Err(e),
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        editor.add_history_entry(line)?;
        if line == "exit" || line == "quit" {
            return Ok(());
        }
        run_and_print(api_proxy, line.to_string()).await;
    }
}

// no args opens the console, otherwise the args are one line. returns the exit code
pub async fn run_cli(api_proxy: &ApiProxy, args: Vec<String>) -> i32 {
    if args.len() > 1 {
        return if run_and_print(api_proxy, args[1..].join(" ")).await {
            0
        } else {
            1
        };
    }
    if let Err(e) = console(api_proxy).await {
        eprintln!("Error: {}", e);
        return 1;
    }
    return 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbose_is_taken_out_of_the_line() {
        let take = |line: &[&str]| {
            let mut args: Vec<String> = line.iter().map(|a| a.to_string()).collect();
            let verbose = take_verbose(&mut args);
            return (verbose, args.join(" "));
        };
        assert_eq!(take(&["spt", "now"]), (false, "spt now".to_string()));
        assert_eq!(take(&["spt", "-v"]), (true, "spt".to_string()));
        assert_eq!(
            take(&["spt", "now", "--verbose", "-i"]),
            (true, "spt now -i".to_string())
        );
        let quoted = "search \"-v\"";
        assert_eq!(take(&["spt", quoted]), (false, format!("spt {}", quoted)));
    }
}
