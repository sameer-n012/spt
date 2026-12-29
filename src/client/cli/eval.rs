use crate::client::cli::formatter;
use crate::client::cli::names::{self, Names, Scope};
use crate::client::cli::parser::{
    parse, tokenize, verify_flags, Arg, CommandNode, Expr, Op, ParseError,
};
use crate::client::core::items::{self, Item};
use crate::client::core::keys::{self, KEYS};
use crate::client::core::playlist_manager::{PlaylistChange, SyncOp};
use crate::client::core::search_manager::SEARCH_TYPES;
use crate::client::core::shuffle;
use crate::client::core::similarity;
use crate::util::uri_helper::{get_uri_type, is_local_playlist, UriType};
use log::debug;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;

// types of commands
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Source,    // adds items to its input
    Transform, // changes its input
    Sink,      // uses its input for a side effect, passes it on
    Action,    // no items, standalone only
}

// command, flags (item commands also get OUTPUT_FLAGS) and its help text
pub struct Spec {
    pub name: &'static str,
    pub kind: Kind,
    flags: &'static [&'static str], // command_flags() gives all of them
    pub usage: &'static str,
    pub about: &'static str,
}

const fn spec(
    name: &'static str,
    kind: Kind,
    flags: &'static [&'static str],
    usage: &'static str,
    about: &'static str,
) -> Spec {
    return Spec {
        name,
        kind,
        flags,
        usage,
        about,
    };
}

const LOCAL: &[&str] = &["--local", "--remote"];

pub const COMMANDS: &[Spec] = &[
    spec("now", Kind::Source, &[], "now", "The item that plays now."),
    spec(
        "recent",
        Kind::Source,
        &["-n"],
        "recent [-n count]",
        "The last count played tracks (1 to 50, default 20). `recent 5` also works.",
    ),
    spec(
        "queue",
        Kind::Source,
        &[],
        "queue",
        "The upcoming items in the queue.",
    ),
    spec(
        "devices",
        Kind::Source,
        &[],
        "devices",
        "Your Spotify devices.",
    ),
    spec(
        "list",
        Kind::Source,
        &[],
        "list [uris]",
        "The items of the input and the uris. Playlists, albums and shows expand.",
    ),
    spec(
        "playlists",
        Kind::Source,
        &["--local", "--remote", "--ours"],
        "playlists [--local|--remote] [--ours]",
        "Your playlists. --local: only playlists not pushed yet, --remote: only Spotify's, \
         --ours: only playlists you own.",
    ),
    spec(
        "search",
        Kind::Source,
        &["--type", "-n"],
        "search <text> [--type t1,t2] [-n count]",
        "Searches Spotify. Types: track, album, artist, playlist, show, episode (default all). \
         -n: 1 to 50 per type (default 10). Quote words that are operators or flags.",
    ),
    spec(
        "sort",
        Kind::Transform,
        &["--by", "--desc"],
        "sort [uris] --by <key> [--desc]",
        "Sorts the items by a key (default name). Items without a value go last.",
    ),
    spec(
        "unique",
        Kind::Transform,
        &[],
        "unique [uris]",
        "Removes repeated items, keeps the first.",
    ),
    spec(
        "head",
        Kind::Transform,
        &["-n"],
        "head [uris] [-n count]",
        "The first count items (default 10).",
    ),
    spec(
        "tail",
        Kind::Transform,
        &["-n"],
        "tail [uris] [-n count]",
        "The last count items (default 10).",
    ),
    spec(
        "shuffle",
        Kind::Transform,
        &["--by"],
        "shuffle [uris] [--by uniform|balanced|familiar|fresh]",
        "Shuffles the items (default balanced). familiar/fresh prefer often/rarely played items.",
    ),
    spec(
        "closest",
        Kind::Transform,
        &["--focus", "--skip-missing"],
        "closest <reference uris> [--focus p] [--skip-missing]",
        "Sorts tracks by similarity to the references. Uses audio features, sets key \
         similarity.",
    ),
    // --<key> for every key in keys::KEYS
    spec(
        "filter",
        Kind::Transform,
        &[],
        "filter [uris] --<key> <value> ...",
        "Keeps items that match all filters. Text: contains, numbers: 50.. ..120 90..120 120, \
         bools: true/false.",
    ),
    spec(
        "queue_add",
        Kind::Sink,
        &[],
        "queue_add [uris]",
        "Adds the items to the queue.",
    ),
    spec(
        "create_playlist",
        Kind::Sink,
        &["--name", "--public", "--private", "--local", "--remote"],
        "create_playlist --name <name> [--public|--private] [--local|--remote] [uris]",
        "Creates a playlist with the items.",
    ),
    spec(
        "playlist_add",
        Kind::Sink,
        LOCAL,
        "playlist_add <playlist> [--local|--remote] [uris]",
        "Adds the items to a playlist.",
    ),
    spec(
        "playlist_remove",
        Kind::Sink,
        LOCAL,
        "playlist_remove <playlist> [--local|--remote] [uris]",
        "Removes the items from a playlist.",
    ),
    spec(
        "device",
        Kind::Sink,
        &[],
        "device [name|id]",
        "Moves playback to a device (or to the first device in the input).",
    ),
    spec(
        "info",
        Kind::Sink,
        &["--features"],
        "info [uris] [--features]",
        "Shows all fields of the items. --features adds the audio features of tracks.",
    ),
    spec(
        "similarity",
        Kind::Sink,
        &["--focus", "--missing", "--skip-missing"],
        "similarity [uris] [--focus p] [--missing] [--skip-missing]",
        "Similarity score of two groups of tracks. The groups are the input (or the first uri) \
         and the uris; uses audio features.",
    ),
    spec("play", Kind::Action, &[], "play", "Resumes playback."),
    spec("pause", Kind::Action, &[], "pause", "Pauses playback."),
    spec(
        "next",
        Kind::Action,
        &[],
        "next [n]",
        "Skips n items (default 1).",
    ),
    spec(
        "previous",
        Kind::Action,
        &[],
        "previous [n]",
        "Goes back n items (default 1).",
    ),
    spec(
        "volume",
        Kind::Action,
        &[],
        "volume [level]",
        "Shows the volume, or sets it (0 to 100).",
    ),
    spec(
        "repeat",
        Kind::Action,
        &[],
        "repeat [off|one|all]",
        "Turns repeat on or off, or sets it. one: the current track, all: the playlist, album \
         or list that plays. Without a mode: all if repeat is off, else off.",
    ),
    spec(
        "playlist_dedupe",
        Kind::Action,
        LOCAL,
        "playlist_dedupe <playlists> [--local|--remote]",
        "Removes repeated items from playlists.",
    ),
    spec(
        "playlist_delete",
        Kind::Action,
        LOCAL,
        "playlist_delete <playlists> [--local|--remote]",
        "Deletes playlists.",
    ),
    spec(
        "push",
        Kind::Action,
        &["--all", "--ours"],
        "push <playlists>|--all [--ours]",
        "Sends pending --local changes to Spotify.",
    ),
    spec(
        "pending",
        Kind::Action,
        &["--all"],
        "pending <playlists>|--all",
        "Shows pending --local changes.",
    ),
    spec(
        "discard",
        Kind::Action,
        &["--all"],
        "discard <playlists>|--all",
        "Removes pending --local changes.",
    ),
];

const OUTPUT_FLAGS: &[&str] = &["-i", "-h", "-l"];

fn kind(name: &str) -> Option<Kind> {
    return COMMANDS.iter().find(|c| c.name == name).map(|c| c.kind);
}

pub fn command_flags() -> HashMap<String, Vec<String>> {
    return COMMANDS
        .iter()
        .map(|c| {
            let mut flags: Vec<String> = c.flags.iter().map(|f| f.to_string()).collect();
            if c.name == "filter" {
                flags.extend(KEYS.iter().map(|k| format!("--{}", k.name)));
            }
            if c.kind != Kind::Action {
                flags.extend(OUTPUT_FLAGS.iter().map(|f| f.to_string()));
            }
            (c.name.to_string(), flags)
        })
        .collect();
}

const KIND_TITLES: &[(Kind, &str)] = &[
    (Kind::Source, "Sources (make items)"),
    (Kind::Transform, "Transforms (change items)"),
    (Kind::Sink, "Sinks (use items, pass them on)"),
    (Kind::Action, "Actions (no items, alone on a line)"),
];

const HELP_FOOTER: &str = "\
Operators: a > b (then: pipe), a | b (or: union), a + b (cat: concat),
  a & b (and: intersection), a - b (minus: difference), ( ) to group.
Item commands print with -h (names, default), -i (uris) or -l (long).
Give items by uri, playlist id or exact name (your playlists, then recent, then search);
  words next to each other are one name, so quote each one: queue_add \"Song A\" \"Song B\".
Type `help <command>` for its usage, `exit` or `quit` to leave.
From the shell, `spt --gui` (or -g) starts the desktop app, and --verbose (or -v) also shows
  the log lines.";

// `help` lists all commands, `help <command>` shows one
pub fn help(topic: Option<&str>) -> Result<String, String> {
    let Some(name) = topic else {
        let width = COMMANDS.iter().map(|c| c.name.len()).max().unwrap_or(0);
        let mut blocks = Vec::new();
        for (kind, title) in KIND_TITLES {
            let lines: Vec<String> = COMMANDS
                .iter()
                .filter(|c| c.kind == *kind)
                .map(|c| {
                    // the list shows only the first sentence, `help <command>` shows all
                    let first = c.about.split_once(". ").map_or(c.about, |(s, _)| s);
                    let first = first.trim_end_matches('.');
                    format!("  {:<w$}  {}.", c.name, first, w = width)
                })
                .collect();
            blocks.push(format!("{}:\n{}", title, lines.join("\n")));
        }
        blocks.push(HELP_FOOTER.to_string());
        return Ok(blocks.join("\n\n"));
    };
    let Some(c) = COMMANDS.iter().find(|c| c.name == name) else {
        return Err(format!(
            "Error: unknown command `{}`, type help for a list",
            name
        ));
    };
    let mut lines = vec![format!("Usage: {}", c.usage), c.about.to_string()];
    match c.name {
        "sort" | "filter" => lines.push(format!(
            "Keys: {}",
            KEYS.iter().map(|k| k.name).collect::<Vec<_>>().join(", ")
        )),
        _ => {}
    }
    if c.kind != Kind::Action {
        lines.push("Output: -h names (default), -i uris, -l long.".to_string());
    }
    return Ok(lines.join("\n"));
}

// a request's result. send so a caller can evaluate on any thread (the gui does)
pub trait Reply<T>: Future<Output = Result<T, String>> + Send {}
impl<T, F: Future<Output = Result<T, String>> + Send> Reply<T> for F {}

// takes &self, so that several requests can run at the same time.
// implementations can use `async fn`
pub trait PlayerApi: Sync {
    fn now(&self) -> impl Reply<Vec<Item>>;
    fn recent(&self, n: u8) -> impl Reply<Vec<Item>>;
    fn queue(&self) -> impl Reply<Vec<Item>>;
    fn devices(&self) -> impl Reply<Vec<Item>>;
    fn queue_add(&self, uris: &[String]) -> impl Reply<String>;
    fn transfer(&self, device_id: &str, name: &str) -> impl Reply<String>;
    fn action(&self, name: &str, args: &[String]) -> impl Reply<String>;
    fn search(&self, query: &str, types: &[String], n: u8) -> impl Reply<Vec<Item>>;
    fn lookup(&self, uri: &str) -> impl Reply<Item>; // one item of any spotify type
    fn expand(&self, uri: &str) -> impl Reply<Vec<Item>>; // playlist or album items by uri
    fn playlists(&self, ours: bool) -> impl Reply<Vec<Item>>; // spotify, then local
    fn audio_features(&self, uris: &[String]) -> impl Reply<HashMap<String, Value>>;
    fn play_stats(&self, uris: &[String]) -> impl Reply<HashMap<String, Value>>;
    fn playlist(&self, change: &PlaylistChange, local: bool) -> impl Reply<String>;
    fn sync(&self, op: &SyncOp, playlists: Option<&[String]>) -> impl Reply<String>;
}

// one part of the top-level pipe chain and the items it gave
#[derive(Debug, Clone)]
pub struct Step {
    pub expr: Expr,
    pub items: Vec<Item>,
}

// result of a line - an action has a message and no steps
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub steps: Vec<Step>,
    pub messages: Vec<String>, // from sinks and actions, in order
}

impl Outcome {
    // the cli output
    pub fn text(&self) -> String {
        let Some(step) = self.steps.last() else {
            return self.messages.join("\n");
        };
        let last = last_command(&step.expr);
        if kind(&last.name) == Some(Kind::Sink) {
            return self.messages.join("\n");
        }
        return format_items(&step.items, output_flag(last));
    }
}

pub fn parse_line(input: &str) -> Result<Expr, String> {
    let flags = command_flags();
    let commands: HashSet<String> = flags.keys().cloned().collect();
    let error = |e: ParseError| match e {
        ParseError::UnknownCommand(_) => format!("Error: {}, type help for a list", e),
        _ => format!("Error: {}", e),
    };
    let expr = parse(&tokenize(input).map_err(error)?, &commands).map_err(error)?;
    verify_flags(&expr, &flags).map_err(error)?;
    return Ok(expr);
}

pub async fn eval<A: PlayerApi>(api: &A, expr: &Expr) -> Result<Outcome, String> {
    if let Some(cmd) = as_action(expr) {
        return Ok(Outcome {
            messages: vec![run_action(api, cmd).await?],
            ..Default::default()
        });
    }
    check_no_actions(expr)?;

    let mut outcome = Outcome::default();
    let mut items = Vec::new();
    for part in pipe_steps(expr) {
        items = eval_expr(api, part, items, &mut outcome.messages, true).await?;
        outcome.steps.push(Step {
            expr: part.clone(),
            items: items.clone(),
        });
    }
    return Ok(outcome);
}

pub fn as_action(expr: &Expr) -> Option<&CommandNode> {
    return match expr {
        Expr::Command(cmd) if kind(&cmd.name) == Some(Kind::Action) => Some(cmd),
        _ => None,
    };
}

async fn run_action<A: PlayerApi>(api: &A, cmd: &CommandNode) -> Result<String, String> {
    let args = item_args(api, cmd).await?;
    if cmd.name.starts_with("playlist_") {
        return playlist_action(api, cmd, &args).await;
    }
    if matches!(cmd.name.as_str(), "push" | "pending" | "discard") {
        return sync_action(api, cmd, &args).await;
    }
    return api.action(&cmd.name, &args).await;
}

pub fn pipe_steps(expr: &Expr) -> Vec<&Expr> {
    return match expr {
        Expr::Binary(Op::Pipe, lhs, rhs) => {
            let mut steps = pipe_steps(lhs);
            steps.extend(pipe_steps(rhs));
            steps
        }
        _ => vec![expr],
    };
}

pub fn has_sink(expr: &Expr) -> bool {
    return match expr {
        Expr::Binary(_, lhs, rhs) => has_sink(lhs) || has_sink(rhs),
        Expr::Command(cmd) => kind(&cmd.name) == Some(Kind::Sink),
    };
}

pub fn check_no_actions(expr: &Expr) -> Result<(), String> {
    match expr {
        Expr::Binary(_, lhs, rhs) => {
            check_no_actions(lhs)?;
            check_no_actions(rhs)
        }
        Expr::Command(cmd) if kind(&cmd.name) == Some(Kind::Action) => Err(format!(
            "Error: `{}` doesn't output items and can't be used with operators",
            cmd.name
        )),
        Expr::Command(_) => Ok(()),
    }
}

fn last_command(expr: &Expr) -> &CommandNode {
    match expr {
        Expr::Command(cmd) => cmd,
        Expr::Binary(_, _, rhs) => last_command(rhs),
    }
}

// without run_sinks, sinks do nothing and pass on their input
pub(super) fn eval_expr<'a, A: PlayerApi>(
    api: &'a A,
    expr: &'a Expr,
    input: Vec<Item>,
    messages: &'a mut Vec<String>,
    run_sinks: bool,
) -> Pin<Box<dyn Future<Output = Result<Vec<Item>, String>> + Send + 'a>> {
    Box::pin(async move {
        match expr {
            Expr::Command(cmd) if !run_sinks && kind(&cmd.name) == Some(Kind::Sink) => Ok(input),
            Expr::Command(cmd) => run_command(api, cmd, input, messages).await,
            Expr::Binary(Op::Pipe, lhs, rhs) => {
                let left = eval_expr(api, lhs, input, messages, run_sinks).await?;
                eval_expr(api, rhs, left, messages, run_sinks).await
            }

            // both operands get same input
            Expr::Binary(op, lhs, rhs) => {
                let left = eval_expr(api, lhs, input.clone(), messages, run_sinks).await?;
                let right = eval_expr(api, rhs, input, messages, run_sinks).await?;
                Ok(match op {
                    Op::Union => items::union(left, right),
                    Op::Cat => items::cat(left, right),
                    Op::Intersect => items::intersect(left, right),
                    Op::Diff => items::diff(left, right),
                    Op::Pipe => right,
                })
            }
        }
    })
}

async fn run_command<A: PlayerApi>(
    api: &A,
    cmd: &CommandNode,
    input: Vec<Item>,
    messages: &mut Vec<String>,
) -> Result<Vec<Item>, String> {
    let (_, values) = split_args(cmd)?;
    let args = item_args(api, cmd).await?;
    debug!("Evaluating command {} with args {:?}", cmd.name, args);

    match cmd.name.as_str() {
        "now" => Ok(items::cat(input, api.now().await?)),
        "recent" => {
            // the number with or without -n, but only one
            let count = match (last_value(&values, "-n"), args.as_slice()) {
                (None, []) => Some(20),
                (Some(n), []) => n.parse::<u8>().ok(),
                (None, [n]) => n.parse::<u8>().ok(),
                _ => None,
            };
            let n = count
                .filter(|n| (1..=50).contains(n))
                .ok_or("Error: recent takes one number from 1 to 50".to_string())?;
            Ok(items::cat(input, api.recent(n).await?))
        }
        "queue" => Ok(items::cat(input, api.queue().await?)),
        "devices" => Ok(items::cat(input, api.devices().await?)),
        "list" => {
            let all = with_args(api, input, &args).await?;
            expand_containers(api, all).await
        }
        "playlists" => {
            // --local: only playlists not pushed yet, --remote: only spotify's
            let local = is_local(cmd)?;
            let narrow = local || has_flag(cmd, "--remote");
            let all = api.playlists(has_flag(cmd, "--ours")).await?;
            let chosen = all
                .into_iter()
                .filter(|p| !narrow || is_local_playlist(&p.id) == local)
                .collect();
            Ok(items::cat(input, chosen))
        }
        "search" => {
            // quotes are needed only for words that are operators or flags ("rock and roll")
            let query = args.join(" ");
            if query.trim().is_empty() {
                return Err("Error: search needs text, e.g. search joy division".to_string());
            }
            let types: Vec<String> = match last_value(&values, "--type") {
                None => SEARCH_TYPES.iter().map(|t| t.to_string()).collect(),
                Some(list) => list.split(',').map(|t| t.trim().to_string()).collect(),
            };
            if let Some(bad) = types.iter().find(|t| !SEARCH_TYPES.contains(&t.as_str())) {
                return Err(format!(
                    "Error: unknown type `{}`, use {}",
                    bad,
                    SEARCH_TYPES.join(", ")
                ));
            }
            let n = match last_value(&values, "-n").map(|n| n.parse::<u8>()) {
                None => 10,
                Some(Ok(n)) if (1..=50).contains(&n) => n,
                _ => return Err("Error: search -n takes a number from 1 to 50".to_string()),
            };
            Ok(items::cat(input, api.search(&query, &types, n).await?))
        }
        "closest" => closest(api, cmd, input, &args, &values).await,
        "similarity" => {
            messages.push(similarity_message(api, cmd, &input, &args, &values).await?);
            Ok(input)
        }
        "shuffle" => {
            let method = shuffle::Method::find(last_value(&values, "--by").unwrap_or("balanced"))?;
            let all = with_args(api, input, &args).await?;
            let stats = if method.needs_stats() {
                let mut uris: Vec<String> = all
                    .iter()
                    .filter(|i| i.is_playable())
                    .map(|i| i.id.clone())
                    .collect();
                uris.sort();
                uris.dedup();
                api.play_stats(&uris).await?
            } else {
                HashMap::new()
            };
            Ok(shuffle::shuffle(
                all,
                method,
                &stats,
                &mut rand::thread_rng(),
            ))
        }
        "head" | "tail" => {
            let n = match last_value(&values, "-n").map(|n| n.parse::<usize>()) {
                None => 10,
                Some(Ok(n)) => n,
                _ => return Err(format!("Error: {} -n takes a number", cmd.name)),
            };
            let mut all = with_args(api, input, &args).await?;
            if cmd.name == "head" {
                all.truncate(n);
            } else {
                all.drain(..all.len().saturating_sub(n));
            }
            Ok(all)
        }
        "sort" => {
            let key = keys::find(last_value(&values, "--by").unwrap_or("name"))?;
            let mut all = with_args(api, input, &args).await?;
            if key.needs_features() {
                add_features(api, &mut all).await?;
            }
            let desc = has_flag(cmd, "--desc");
            all.sort_by(|a, b| key.compare(a, b, desc));
            Ok(all)
        }
        "unique" => {
            let mut seen = HashSet::new();
            let all = with_args(api, input, &args).await?;
            Ok(all
                .into_iter()
                .filter(|i| seen.insert(i.id.clone()))
                .collect())
        }
        "filter" => {
            if values.is_empty() {
                return Err("Error: filter needs a key and value, e.g. --tempo 90..120".to_string());
            }
            let mut filters = Vec::new();
            for (flag, value) in &values {
                let key = keys::find(&flag[2..])?;
                filters.push((key, key.parse_filter(value)?));
            }
            let mut all = with_args(api, input, &args).await?;
            if filters.iter().any(|(key, _)| key.needs_features()) {
                add_features(api, &mut all).await?;
            }
            all.retain(|item| filters.iter().all(|(key, f)| key.matches(f, item)));
            Ok(all)
        }
        "queue_add" => {
            let all = playable(api, cmd, input, &args).await?;
            messages.push(api.queue_add(&ids(&all)).await?);
            Ok(all)
        }
        "create_playlist" => {
            let local = is_local(cmd)?;
            if has_flag(cmd, "--public") && has_flag(cmd, "--private") {
                return Err("Error: use --public or --private, not both".to_string());
            }
            let Some((_, first)) = values.iter().rev().find(|(f, _)| f == "--name") else {
                return Err("Error: create_playlist needs --name <name>".to_string());
            };
            // one-shot mode splits a multi-word name into args, so words that are not uris
            // are part of the name
            let (uris, words): (Vec<String>, Vec<String>) = args
                .into_iter()
                .partition(|a| a.starts_with("spotify:") || a.starts_with("spt:"));
            let name = std::iter::once(first.clone())
                .chain(words)
                .collect::<Vec<_>>()
                .join(" ");
            let all = playable(api, cmd, input, &uris).await?;
            let change = PlaylistChange::Create {
                name,
                public: has_flag(cmd, "--public"),
                uris: ids(&all),
            };
            messages.push(api.playlist(&change, local).await?);
            Ok(all)
        }
        "playlist_add" | "playlist_remove" => {
            let local = is_local(cmd)?;
            let Some((playlist, uris)) = args.split_first().filter(|(p, _)| is_playlist(p)) else {
                return Err(format!("Error: {} needs a playlist uri first", cmd.name));
            };
            let all = playable(api, cmd, input, uris).await?;
            if all.is_empty() {
                return Err(format!("Error: {} got no items", cmd.name));
            }
            let (playlist, uris) = (playlist.clone(), ids(&all));
            let change = if cmd.name == "playlist_add" {
                PlaylistChange::Add { playlist, uris }
            } else {
                PlaylistChange::Remove { playlist, uris }
            };
            messages.push(api.playlist(&change, local).await?);
            Ok(all)
        }
        "info" => {
            // items are looked up, no expansion
            let mut all = input;
            all.extend(args.iter().map(|uri| Item::new(uri, None)));
            for item in all.iter_mut().filter(|i| i.data.is_none()) {
                *item = api.lookup(&item.id).await?;
            }
            let features = has_flag(cmd, "--features");
            if features {
                add_features(api, &mut all).await?;
            }
            let blocks: Vec<String> = all
                .iter()
                .map(|item| match &item.data {
                    Some(data) if !item.is_device() => formatter::print_item_info(data, features),
                    _ => format_item(item, Format::Long),
                })
                .collect();
            messages.push(if blocks.is_empty() {
                "No items.".to_string()
            } else {
                blocks.join("\n\n")
            });
            Ok(all)
        }
        "device" => {
            let (id, name) = if args.is_empty() {
                let Some(device) = input.iter().find(|i| i.is_device()) else {
                    return Err("Error: device needs a device name, id or input".to_string());
                };
                (device_id(&device.id), device_name(device))
            } else {
                find_device(api, &args.join(" ")).await?
            };
            messages.push(api.transfer(&id, &name).await?);
            Ok(input)
        }
        _ => Err(format!("Error: unknown command `{}`", cmd.name)),
    }
}

// focus=1: regular mean,
// focus>1: closer to the best match
fn focus(values: &[(String, String)]) -> Result<f64, String> {
    return match last_value(values, "--focus").map(|p| p.parse::<f64>()) {
        None => Ok(1.0),
        Some(Ok(p)) if p.is_finite() && p >= 1.0 => Ok(p),
        _ => Err("Error: --focus takes a number of 1 or more".to_string()),
    };
}

async fn tracks_with_features<A: PlayerApi>(
    api: &A,
    items: Vec<Item>,
    skip_missing: bool,
) -> Result<Vec<Item>, String> {
    let all = resolve(api, items).await?;
    let mut tracks: Vec<Item> = expand_containers(api, all)
        .await?
        .into_iter()
        .filter(similarity::is_track)
        .collect();
    add_features(api, &mut tracks).await?;
    if skip_missing {
        tracks.retain(similarity::has_features);
    }
    return Ok(tracks);
}

fn data_of(items: &[Item]) -> Vec<&Value> {
    return items.iter().filter_map(|i| i.data.as_ref()).collect();
}

// input sorted by similarity to the reference tracks, highest first
// items with none are last
async fn closest<A: PlayerApi>(
    api: &A,
    cmd: &CommandNode,
    input: Vec<Item>,
    args: &[String],
    values: &[(String, String)],
) -> Result<Vec<Item>, String> {
    let focus = focus(values)?;
    let skip = has_flag(cmd, "--skip-missing");
    let reference = args.iter().map(|uri| Item::new(uri, None)).collect();
    let reference = tracks_with_features(api, reference, skip).await?;
    if reference.is_empty() {
        return Err(
            "Error: closest needs reference tracks, e.g. closest spotify:playlist:…".to_string(),
        );
    }
    let mut all = resolve(api, input).await?;
    add_features(api, &mut all).await?;
    if skip {
        all.retain(|i| !similarity::is_track(i) || similarity::has_features(i));
    }
    let refs = data_of(&reference);
    for item in all.iter_mut().filter(|i| similarity::is_track(i)) {
        if let Some(data) = item.data.as_mut() {
            if let Some(score) = similarity::closeness(data, &refs, focus) {
                data["similarity"] = Value::from(score);
            }
        }
    }
    let key = keys::find("similarity")?;
    all.sort_by(|a, b| key.compare(a, b, true));
    return Ok(all);
}

async fn similarity_message<A: PlayerApi>(
    api: &A,
    cmd: &CommandNode,
    input: &[Item],
    args: &[String],
    values: &[(String, String)],
) -> Result<String, String> {
    let focus = focus(values)?;
    let skip = has_flag(cmd, "--skip-missing");
    let to_items = |uris: &[String]| uris.iter().map(|uri| Item::new(uri, None)).collect();
    let (left, right): (Vec<Item>, Vec<Item>) = match args.split_first() {
        _ if !input.is_empty() => (input.to_vec(), to_items(args)),
        Some((first, rest)) => (to_items(std::slice::from_ref(first)), to_items(rest)),
        None => (Vec::new(), Vec::new()),
    };
    if right.is_empty() {
        return Err("Error: similarity needs two sides, e.g. similarity <uri> <uri>".to_string());
    }
    let left = tracks_with_features(api, left, false).await?;
    let right = tracks_with_features(api, right, false).await?;
    let total = left.len() + right.len();
    let missing = left
        .iter()
        .chain(&right)
        .filter(|i| !similarity::has_features(i))
        .count();
    let keep = |items: Vec<Item>| -> Vec<Item> {
        items
            .into_iter()
            .filter(|i| !skip || similarity::has_features(i))
            .collect()
    };
    let (left, right) = (keep(left), keep(right));
    let score = similarity::similarity(&data_of(&left), &data_of(&right), focus)
        .ok_or("Error: similarity needs tracks on both sides".to_string())?;

    let mut message = format!("{:.3}", score);
    if has_flag(cmd, "--missing") {
        let what = if skip {
            "skipped, no audio features"
        } else {
            "without audio features"
        };
        message.push_str(&format!(" ({} of {} tracks {})", missing, total, what));
    }
    return Ok(message);
}

// playlist_dedupe / playlist_delete <playlist uris>, stops at the first error
async fn playlist_action<A: PlayerApi>(
    api: &A,
    cmd: &CommandNode,
    args: &[String],
) -> Result<String, String> {
    let local = is_local(cmd)?;
    if args.is_empty() {
        return Err(format!("Error: {} needs a playlist uri", cmd.name));
    }
    if let Some(bad) = args.iter().find(|a| !is_playlist(a)) {
        return Err(format!("Error: {} is not a playlist uri", bad));
    }
    let mut messages = Vec::new();
    for playlist in args {
        let playlist = playlist.clone();
        let change = if cmd.name == "playlist_dedupe" {
            PlaylistChange::Dedupe { playlist }
        } else {
            PlaylistChange::Delete { playlist }
        };
        messages.push(api.playlist(&change, local).await?);
    }
    return Ok(messages.join("\n"));
}

// push / pending / discard <playlist uris> | --all
// --all is required for every playlist, so a bare `discard` can't drop everything
async fn sync_action<A: PlayerApi>(
    api: &A,
    cmd: &CommandNode,
    args: &[String],
) -> Result<String, String> {
    let all = has_flag(cmd, "--all");
    match (all, args.is_empty()) {
        (false, true) => return Err(format!("Error: {} needs playlist uris or --all", cmd.name)),
        (true, false) => return Err("Error: use playlist uris or --all, not both".to_string()),
        _ => {}
    }
    if let Some(bad) = args.iter().find(|a| !is_playlist(a)) {
        return Err(format!("Error: {} is not a playlist uri", bad));
    }
    let op = match cmd.name.as_str() {
        "push" => SyncOp::Push {
            ours: has_flag(cmd, "--ours"),
        },
        "pending" => SyncOp::Pending,
        _ => SyncOp::Discard,
    };
    return api.sync(&op, if all { None } else { Some(args) }).await;
}

// --local (DB copy only) or --remote (default)
fn is_local(cmd: &CommandNode) -> Result<bool, String> {
    let local = has_flag(cmd, "--local");
    if local && has_flag(cmd, "--remote") {
        return Err("Error: use --local or --remote, not both".to_string());
    }
    return Ok(local);
}

fn has_flag(cmd: &CommandNode, flag: &str) -> bool {
    return cmd.args.iter().any(|a| a.is_flag() && a.text == flag);
}

fn is_playlist(uri: &str) -> bool {
    return matches!(get_uri_type(uri), UriType::Playlist);
}

// input followed by the uri args, playlists/albums/shows expanded
// then all must be tracks or episodes
async fn playable<A: PlayerApi>(
    api: &A,
    cmd: &CommandNode,
    input: Vec<Item>,
    uris: &[String],
) -> Result<Vec<Item>, String> {
    let mut all = input;
    all.extend(uris.iter().map(|uri| Item::new(uri, None)));
    if let Some(bad) = all
        .iter()
        .find(|i| !i.is_playable() && !is_container(&i.id))
    {
        return Err(format!("Error: {} can't use {}", cmd.name, bad.id));
    }
    return expand_containers(api, all).await;
}

fn is_container(uri: &str) -> bool {
    return matches!(
        get_uri_type(uri),
        UriType::Playlist | UriType::Album | UriType::Show
    );
}

// playlists/albums/shows replaced by their items
async fn expand_containers<A: PlayerApi>(api: &A, items: Vec<Item>) -> Result<Vec<Item>, String> {
    let mut result = Vec::new();
    for item in items {
        if is_container(&item.id) {
            result.extend(api.expand(&item.id).await?);
        } else {
            result.push(item);
        }
    }
    return Ok(result);
}

fn ids(items: &[Item]) -> Vec<String> {
    return items.iter().map(|i| i.id.clone()).collect();
}

async fn find_device<A: PlayerApi>(api: &A, wanted: &str) -> Result<(String, String), String> {
    // an id match comes before a name match (name case ignored)
    let devices = api.devices().await?;
    return names::find(&devices, &device_id(wanted))
        .map(|d| (device_id(&d.id), device_name(d)))
        .ok_or(format!("Error: device '{}' not found", wanted));
}

fn device_id(id: &str) -> String {
    return id.strip_prefix("device:").unwrap_or(id).to_string();
}

fn device_name(item: &Item) -> String {
    return item
        .data
        .as_ref()
        .and_then(|d| d["name"].as_str())
        .unwrap_or(&item.id)
        .to_string();
}

// input followed by the items given as uri args, with data infilled
async fn with_args<A: PlayerApi>(
    api: &A,
    input: Vec<Item>,
    args: &[String],
) -> Result<Vec<Item>, String> {
    let mut all = input;
    all.extend(args.iter().map(|uri| Item::new(uri, None)));
    return resolve(api, all).await;
}

// items without data infilled
// playlists/albums/shows expand to their items, tracks/episodes are looked up
async fn resolve<A: PlayerApi>(api: &A, items: Vec<Item>) -> Result<Vec<Item>, String> {
    let mut result = Vec::new();
    for item in items {
        if item.data.is_some() {
            result.push(item);
            continue;
        }
        match get_uri_type(&item.id) {
            UriType::Playlist | UriType::Album | UriType::Show => {
                result.extend(api.expand(&item.id).await?)
            }
            UriType::Track | UriType::Episode => result.push(api.lookup(&item.id).await?),
            _ => {
                return Err(format!(
                    "Error: can't use `{}`, give track, episode, album, show or playlist uris",
                    item.id
                ))
            }
        }
    }
    return Ok(result);
}

// adds audio features
async fn add_features<A: PlayerApi>(api: &A, items: &mut [Item]) -> Result<(), String> {
    let mut uris = Vec::new();
    for item in items.iter() {
        let missing = item
            .data
            .as_ref()
            .is_some_and(|d| d.get("audio_features").is_none());
        if missing && item.id.starts_with("spotify:track:") && !uris.contains(&item.id) {
            uris.push(item.id.clone());
        }
    }
    if uris.is_empty() {
        return Ok(());
    }
    let features = api.audio_features(&uris).await?;
    for item in items.iter_mut() {
        if let (Some(data), Some(f)) = (item.data.as_mut(), features.get(&item.id)) {
            data["audio_features"] = f.clone();
        }
    }
    return Ok(());
}

pub fn takes_value(command: &str, flag: &str) -> bool {
    return matches!(flag, "--by" | "--name" | "--type" | "-n" | "--focus")
        || (command == "filter" && flag.starts_with("--"));
}

fn last_value<'a>(values: &'a [(String, String)], flag: &str) -> Option<&'a str> {
    return values
        .iter()
        .rev()
        .find(|(f, _)| f == flag)
        .map(|(_, v)| v.as_str());
}

type SplitArgs = (Vec<String>, Vec<(String, String)>);

// what a command's plain args name: (first arg, other args). None = the args are not
// items (numbers, search text, a playlist name to create, a device)
fn arg_scopes(name: &str) -> Option<(Scope, Scope)> {
    return match name {
        "playlist_add" | "playlist_remove" => Some((Scope::Playlist, Scope::Any)),
        "playlist_dedupe" | "playlist_delete" | "push" | "pending" | "discard" => {
            Some((Scope::Playlist, Scope::Playlist))
        }
        "list" | "sort" | "unique" | "head" | "tail" | "shuffle" | "closest" | "filter"
        | "queue_add" | "info" | "similarity" => Some((Scope::Any, Scope::Any)),
        _ => None,
    };
}

// the plain args, with item names turned into uris
async fn item_args<A: PlayerApi>(api: &A, cmd: &CommandNode) -> Result<Vec<String>, String> {
    let (plain, _) = split(cmd)?;
    let Some((first, rest)) = arg_scopes(&cmd.name) else {
        return Ok(plain.iter().map(|a| a.text.clone()).collect());
    };
    let mut names = Names::default();
    let mut uris = Vec::new();
    for (i, text) in names::group(&plain).iter().enumerate() {
        let scope = if i == 0 { first } else { rest };
        uris.push(names.resolve(api, text, scope).await?);
    }
    return Ok(uris);
}

fn split_args(cmd: &CommandNode) -> Result<SplitArgs, String> {
    let (plain, values) = split(cmd)?;
    return Ok((plain.iter().map(|a| a.text.clone()).collect(), values));
}

// plain args (quoting kept) and flag values
#[allow(clippy::type_complexity)] // a private pair, a type alias would hide less than it adds
fn split(cmd: &CommandNode) -> Result<(Vec<&Arg>, Vec<(String, String)>), String> {
    let mut plain = Vec::new();
    let mut values = Vec::new();
    let mut args = cmd.args.iter();
    while let Some(arg) = args.next() {
        if !arg.is_flag() {
            plain.push(arg);
        } else if takes_value(&cmd.name, &arg.text) {
            match args.next() {
                Some(value) if !value.is_flag() => {
                    values.push((arg.text.clone(), value.text.clone()))
                }
                _ => return Err(format!("Error: {} needs a value", arg.text)),
            }
        }
    }
    return Ok((plain, values));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Ids,
    Short,
    Long,
}

fn output_flag(cmd: &CommandNode) -> Format {
    return cmd
        .args
        .iter()
        .filter(|a| a.is_flag())
        .rev()
        .find_map(|a| match a.text.as_str() {
            "-i" => Some(Format::Ids),
            "-h" => Some(Format::Short),
            "-l" => Some(Format::Long),
            _ => None,
        })
        .unwrap_or(Format::Short);
}

fn format_items(items: &[Item], format: Format) -> String {
    if items.is_empty() {
        return match format {
            Format::Ids => String::new(),
            _ => "No items.".to_string(),
        };
    }
    return items
        .iter()
        .map(|item| format_item(item, format))
        .collect::<Vec<_>>()
        .join("\n");
}

fn format_item(item: &Item, format: Format) -> String {
    let Some(data) = &item.data else {
        return item.id.clone();
    };
    match format {
        Format::Ids => item.id.clone(),
        Format::Short if item.is_device() => device_name(item),
        Format::Long if item.is_device() => format!(
            "{} ({}, {}, {}%, {})",
            device_name(item),
            data["type"].as_str().unwrap_or("unknown"),
            if data["is_active"].as_bool().unwrap_or(false) {
                "active"
            } else {
                "inactive"
            },
            data["volume_percent"],
            item.id
        ),
        Format::Long if data["similarity"].is_number() => format!(
            "{} ({:.3})",
            formatter::print_item_pretty(data, 0),
            data["similarity"].as_f64().unwrap_or(0.0)
        ),
        _ => formatter::print_item_pretty(data, 0),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    fn track(id: &str) -> Item {
        let data = json!({"type": "track", "uri": format!("spotify:track:{}", id),
            "name": id.to_uppercase(), "album": {"name": "Album"}, "artists": [{"name": "Artist"}]});
        return Item::new(&format!("spotify:track:{}", id), Some(data));
    }

    fn device(id: &str, name: &str) -> Item {
        let data = json!({"id": id, "name": name, "type": "Computer", "is_active": true,
            "volume_percent": 40});
        return Item::new(&format!("device:{}", id), Some(data));
    }

    #[derive(Default)]
    pub struct FakeApi {
        fail_recent: bool,
        log: Mutex<Vec<String>>,
    }

    impl FakeApi {
        fn call(&self, call: String) {
            self.log.lock().unwrap().push(call);
        }
        pub fn calls(&self) -> Vec<String> {
            return self.log.lock().unwrap().clone();
        }
        pub fn clear(&self) {
            self.log.lock().unwrap().clear();
        }
    }

    impl PlayerApi for FakeApi {
        async fn now(&self) -> Result<Vec<Item>, String> {
            return Ok(vec![track("a")]);
        }
        async fn recent(&self, n: u8) -> Result<Vec<Item>, String> {
            if self.fail_recent {
                return Err("Error: recent failed".to_string());
            }
            return Ok(["a", "b", "c", "a"]
                .iter()
                .take(n as usize)
                .map(|id| track(id))
                .collect());
        }
        async fn queue(&self) -> Result<Vec<Item>, String> {
            return Ok(vec![track("b"), track("d")]);
        }
        async fn devices(&self) -> Result<Vec<Item>, String> {
            return Ok(vec![device("d1", "Living Room"), device("d2", "Phone")]);
        }
        async fn queue_add(&self, uris: &[String]) -> Result<String, String> {
            self.call(format!("queue_add {}", uris.join(" ")));
            return Ok(format!("Added {} to queue.", uris.len()));
        }
        async fn transfer(&self, device_id: &str, name: &str) -> Result<String, String> {
            self.call(format!("transfer {}", device_id));
            return Ok(format!("Changing playback device to {}", name));
        }
        async fn action(&self, name: &str, args: &[String]) -> Result<String, String> {
            self.call(format!("{} {}", name, args.join(" ")).trim().to_string());
            return Ok(format!("ran {}", name));
        }
        async fn lookup(&self, uri: &str) -> Result<Item, String> {
            let id = uri.strip_prefix("spotify:track:").ok_or("not a track")?;
            return Ok(track(id));
        }
        async fn search(&self, query: &str, types: &[String], n: u8) -> Result<Vec<Item>, String> {
            self.call(format!("search {} [{}] {}", query, types.join(","), n));
            let mut found: Vec<Item> = Vec::new();
            if types.iter().any(|t| t == "track") {
                found.extend((0..n).map(|i| track(&format!("s{}", i))));
            }
            if types.iter().any(|t| t == "album") {
                let data = json!({"type": "album", "uri": "spotify:album:x", "name": "LP",
                    "artists": [{"name": "Band"}]});
                found.push(Item::new("spotify:album:x", Some(data)));
            }
            if types.iter().any(|t| t == "artist") {
                let data = json!({"type": "artist", "uri": "spotify:artist:z", "name": "Band"});
                found.push(Item::new("spotify:artist:z", Some(data)));
            }
            return Ok(found);
        }
        // playlist p = b c a
        async fn expand(&self, uri: &str) -> Result<Vec<Item>, String> {
            self.call(format!("expand {}", uri));
            return Ok(vec![track("b"), track("c"), track("a")]);
        }
        // a has play data, others none
        async fn play_stats(&self, uris: &[String]) -> Result<HashMap<String, Value>, String> {
            self.call(format!("play_stats {}", uris.join(" ")));
            let a = "spotify:track:a".to_string();
            return Ok(uris
                .iter()
                .filter(|u| **u == a)
                .map(|u| {
                    (
                        u.clone(),
                        json!({"uri": u, "play_count": 3, "recency": 2.0}),
                    )
                })
                .collect());
        }
        // a 120 bpm, b 90 bpm, others unknown
        async fn audio_features(&self, uris: &[String]) -> Result<HashMap<String, Value>, String> {
            self.call(format!("audio_features {}", uris.len()));
            let tempo = |id: &str| json!({"tempo": if id.ends_with('a') { 120 } else { 90 }});
            return Ok(uris
                .iter()
                .filter(|u| u.ends_with('a') || u.ends_with('b'))
                .map(|u| (u.clone(), tempo(u)))
                .collect());
        }
        async fn playlist(&self, change: &PlaylistChange, local: bool) -> Result<String, String> {
            let suffix = if local { " local" } else { "" };
            self.call(format!("{:?}{}", change, suffix));
            return Ok("changed".to_string());
        }
        async fn sync(&self, op: &SyncOp, playlists: Option<&[String]>) -> Result<String, String> {
            self.call(format!("{:?} {:?}", op, playlists));
            return Ok("synced".to_string());
        }
        // spotify playlist p, then local playlist 1
        async fn playlists(&self, ours: bool) -> Result<Vec<Item>, String> {
            self.call(format!("playlists ours={}", ours));
            let playlist = |uri: &str, name: &str| {
                Item::new(
                    uri,
                    Some(json!({"type": "playlist", "uri": uri, "name": name})),
                )
            };
            return Ok(vec![
                playlist("spotify:playlist:p", "Road Trip"),
                playlist("spt:playlist:1", "Draft"),
            ]);
        }
    }

    #[tokio::test]
    async fn playlists_source() {
        let api = FakeApi::default();
        let ids = |out: String| -> Vec<String> { out.lines().map(String::from).collect() };
        assert_eq!(
            ids(run(&api, "playlists -i").await.unwrap()),
            ["spotify:playlist:p", "spt:playlist:1"]
        );
        assert_eq!(
            ids(run(&api, "playlists --local -i").await.unwrap()),
            ["spt:playlist:1"]
        );
        assert_eq!(
            ids(run(&api, "playlists --remote --ours -i").await.unwrap()),
            ["spotify:playlist:p"]
        );
        assert_eq!(
            ids(run(&api, "playlists > filter --name road -i")
                .await
                .unwrap()),
            ["spotify:playlist:p"]
        );
        assert!(run(&api, "playlists --local --remote").await.is_err());
        assert_eq!(
            api.calls(),
            [
                "playlists ours=false",
                "playlists ours=false",
                "playlists ours=true",
                "playlists ours=false",
            ]
        );
    }

    #[tokio::test]
    async fn push_pending_discard() {
        let api = FakeApi::default();
        run(&api, "push --all --ours").await.unwrap();
        run(&api, "pending spt:playlist:2 spotify:playlist:p")
            .await
            .unwrap();
        run(&api, "discard spt:playlist:2").await.unwrap();
        assert_eq!(
            api.calls(),
            [
                "Push { ours: true } None",
                "Pending Some([\"spt:playlist:2\", \"spotify:playlist:p\"])",
                "Discard Some([\"spt:playlist:2\"])",
            ]
        );

        api.clear();
        for bad in [
            "discard",
            "push spt:playlist:2 --all",
            "pending spotify:track:a",
            "discard --all --ours",
            "now > push --all",
        ] {
            assert!(run(&api, bad).await.is_err(), "{}", bad);
        }
        assert!(api.calls().is_empty());
    }

    #[test]
    fn help_text() {
        let all = help(None).unwrap();
        for c in COMMANDS {
            // usage starts with the command, each command is listed once in the overview
            assert!(c.usage.starts_with(c.name), "{}", c.name);
            assert!(!c.about.is_empty(), "{}", c.name);
            assert_eq!(
                all.lines()
                    .filter(|l| l.split_whitespace().next() == Some(c.name))
                    .count(),
                1,
                "{}",
                c.name
            );
        }
        for (kind, _) in KIND_TITLES {
            assert!(COMMANDS.iter().any(|c| c.kind == *kind));
        }
        let sort = help(Some("sort")).unwrap();
        assert!(sort.starts_with("Usage: sort"));
        assert!(sort.contains("tempo") && sort.contains("Output:"));
        assert!(!help(Some("play")).unwrap().contains("Output:"));
        assert!(help(Some("foo")).unwrap_err().contains("type help"));
    }

    async fn run(api: &FakeApi, input: &str) -> Result<String, String> {
        return Ok(eval(api, &parse_line(input)?).await?.text());
    }

    #[tokio::test]
    async fn outcome_has_steps_and_messages() {
        let api = FakeApi::default();
        let line = parse_line("recent 2 | now > (queue_add > head -n 1) > info").unwrap();
        let outcome = eval(&api, &line).await.unwrap();
        let steps: Vec<String> = outcome.steps.iter().map(|s| s.expr.to_string()).collect();
        assert_eq!(steps, ["recent 2 | now", "queue_add", "head -n 1", "info"]);
        let counts: Vec<usize> = outcome.steps.iter().map(|s| s.items.len()).collect();
        assert_eq!(counts, [2, 2, 1, 1]);
        assert_eq!(outcome.messages[0], "Added 2 to queue.");
        assert_eq!(outcome.messages.len(), 2);

        let action = eval(&api, &parse_line("next").unwrap()).await.unwrap();
        assert!(action.steps.is_empty());
        assert_eq!(action.text(), "ran next");
        assert!(parse_line("nope").unwrap_err().contains("type help"));
    }

    #[tokio::test]
    async fn output_formats() {
        let api = FakeApi::default();
        assert_eq!(
            run(&api, "recent 2").await.unwrap(),
            "\"A\" - Album by Artist\n\"B\" - Album by Artist"
        );
        assert_eq!(
            run(&api, "recent 2 -i").await.unwrap(),
            "spotify:track:a\nspotify:track:b"
        );
        assert_eq!(
            run(&api, "devices -i").await.unwrap(),
            "device:d1\ndevice:d2"
        );
        assert_eq!(run(&api, "devices").await.unwrap(), "Living Room\nPhone");
        assert_eq!(
            run(&api, "devices -l").await.unwrap().lines().next(),
            Some("Living Room (Computer, active, 40%, device:d1)")
        );
        // only the last command's flag matters
        assert_eq!(
            run(&api, "now -l > now -i").await.unwrap(),
            "spotify:track:a\nspotify:track:a"
        );
    }

    #[tokio::test]
    async fn set_operators_and_pipes() {
        let api = FakeApi::default();
        let ids = |s: Result<String, String>| s.unwrap().replace('\n', " ");
        // recent 4 = a b c a, queue = b d
        assert_eq!(
            ids(run(&api, "recent 4 | queue -i").await),
            "spotify:track:a spotify:track:b spotify:track:c spotify:track:a spotify:track:d"
        );
        assert_eq!(
            ids(run(&api, "recent 4 & queue -i").await),
            "spotify:track:b"
        );
        assert_eq!(
            ids(run(&api, "recent 4 minus now -i").await),
            "spotify:track:b spotify:track:c spotify:track:a"
        );
        assert_eq!(
            ids(run(&api, "now > queue -i").await),
            "spotify:track:a spotify:track:b spotify:track:d"
        );
    }

    #[tokio::test]
    async fn sinks() {
        let api = FakeApi::default();
        assert_eq!(
            run(&api, "recent 2 > queue_add").await.unwrap(),
            "Added 2 to queue."
        );
        assert_eq!(
            run(&api, "devices > device").await.unwrap(),
            "Changing playback device to Living Room"
        );
        run(&api, "device Phone").await.unwrap();
        run(&api, "device device:d1").await.unwrap();
        run(&api, "device d2").await.unwrap();
        assert_eq!(
            api.calls(),
            [
                "queue_add spotify:track:a spotify:track:b",
                "transfer d1",
                "transfer d2",
                "transfer d1",
                "transfer d2"
            ]
        );
        assert!(run(&api, "device Kitchen").await.is_err());
    }

    // names: own playlists/devices (id first), then recent, then search
    #[tokio::test]
    async fn names_instead_of_uris() {
        let api = FakeApi::default();
        let ids = |out: String| -> Vec<String> { out.lines().map(String::from).collect() };
        // playlist name (case ignored) and playlist id, words next to each other are one name
        assert_eq!(ids(run(&api, "list -i road trip").await.unwrap()).len(), 3);
        assert_eq!(
            api.calls(),
            ["playlists ours=false", "expand spotify:playlist:p"]
        );
        api.clear();
        assert_eq!(
            run(&api, "list -i p").await.unwrap(),
            "spotify:track:b\nspotify:track:c\nspotify:track:a"
        );
        // recent (tracks are named by their id in upper case), then search
        assert_eq!(
            run(&api, "unique -i c \"s3\"").await.unwrap(),
            "spotify:track:c\nspotify:track:s3"
        );
        assert!(api.calls().iter().any(|c| c.starts_with("search s3 ")));
        assert!(!api.calls().iter().any(|c| c.starts_with("search c ")));
        assert!(run(&api, "queue_add no such song")
            .await
            .unwrap_err()
            .contains("nothing named `no such song`"));

        // playlist slots match own playlists only
        api.clear();
        run(&api, "playlist_add Road Trip spotify:track:a")
            .await
            .unwrap();
        run(&api, "push draft").await.unwrap();
        assert_eq!(
            api.calls(),
            [
                "playlists ours=false".to_string(),
                format!(
                    "{:?}",
                    PlaylistChange::Add {
                        playlist: "spotify:playlist:p".to_string(),
                        uris: vec!["spotify:track:a".to_string()]
                    }
                ),
                "playlists ours=false".to_string(),
                "Push { ours: false } Some([\"spt:playlist:1\"])".to_string(),
            ]
        );
        assert!(run(&api, "playlist_dedupe Phone")
            .await
            .unwrap_err()
            .contains("no playlist named `Phone`"));
        // devices: case ignored
        run(&api, "device phone").await.unwrap();
        assert_eq!(api.calls().last().unwrap(), "transfer d2");
    }

    #[tokio::test]
    async fn playlist_changes() {
        let api = FakeApi::default();
        let (a, b) = ("spotify:track:a".to_string(), "spotify:track:b".to_string());
        let p = "spotify:playlist:p".to_string();

        // sinks pass their items on, a multi-word name comes from one-shot word splitting
        assert_eq!(
            run(
                &api,
                "recent 1 > create_playlist --name My Mix spotify:track:b -i"
            )
            .await
            .unwrap(),
            "changed"
        );
        run(&api, "create_playlist --name \"x y\" --public")
            .await
            .unwrap();
        run(&api, "recent 2 > playlist_add spotify:playlist:p --remote")
            .await
            .unwrap();
        run(&api, "playlist_remove spotify:playlist:p spotify:track:a")
            .await
            .unwrap();
        assert_eq!(
            run(
                &api,
                "playlist_dedupe spotify:playlist:p spotify:playlist:q"
            )
            .await
            .unwrap(),
            "changed\nchanged"
        );
        run(&api, "playlist_delete spotify:playlist:p")
            .await
            .unwrap();
        let expected = [
            PlaylistChange::Create {
                name: "My Mix".to_string(),
                public: false,
                uris: vec![a.clone(), b.clone()],
            },
            PlaylistChange::Create {
                name: "x y".to_string(),
                public: true,
                uris: vec![],
            },
            PlaylistChange::Add {
                playlist: p.clone(),
                uris: vec![a.clone(), b.clone()],
            },
            PlaylistChange::Remove {
                playlist: p.clone(),
                uris: vec![a.clone()],
            },
            PlaylistChange::Dedupe {
                playlist: p.clone(),
            },
            PlaylistChange::Dedupe {
                playlist: "spotify:playlist:q".to_string(),
            },
            PlaylistChange::Delete { playlist: p },
        ];
        let expected: Vec<String> = expected.iter().map(|c| format!("{:?}", c)).collect();
        assert_eq!(api.calls(), expected);

        api.clear();
        let l = "spt:playlist:3".to_string();
        run(&api, "create_playlist --name x --local spt:track:z")
            .await
            .unwrap_err();
        run(&api, "now > create_playlist --name x --local")
            .await
            .unwrap();
        run(&api, "now > playlist_add spt:playlist:3 --local")
            .await
            .unwrap();
        run(&api, "playlist_delete spt:playlist:3 --local")
            .await
            .unwrap();
        let expected = [
            PlaylistChange::Create {
                name: "x".to_string(),
                public: false,
                uris: vec![a.clone()],
            },
            PlaylistChange::Add {
                playlist: l.clone(),
                uris: vec![a.clone()],
            },
            PlaylistChange::Delete { playlist: l },
        ];
        let expected: Vec<String> = expected.iter().map(|c| format!("{:?} local", c)).collect();
        assert_eq!(api.calls(), expected);

        // nothing reaches api on bad input
        api.clear();
        for bad in [
            "create_playlist",
            "create_playlist --name x --local --remote",
            "create_playlist --name x --public --private",
            "devices > create_playlist --name x",
            "playlist_add spotify:playlist:p",
            "playlist_add spotify:track:a",
            "now > playlist_add",
            "now > playlist_remove spotify:playlist:p --local --remote",
            "playlist_dedupe",
            "playlist_delete spotify:playlist:p spotify:album:x",
            "now > playlist_delete spotify:playlist:p",
        ] {
            assert!(run(&api, bad).await.is_err(), "{}", bad);
        }
        assert!(api.calls().is_empty());
    }

    #[tokio::test]
    async fn search_source() {
        let api = FakeApi::default();
        assert_eq!(
            run(&api, "search joy division -n 2 --type track,album")
                .await
                .unwrap(),
            "\"S0\" - Album by Artist\n\"S1\" - Album by Artist\n\"LP\" by Band"
        );
        assert_eq!(
            run(&api, "now > search --type track -n 1 \"love will\" -i")
                .await
                .unwrap(),
            "spotify:track:a\nspotify:track:s0"
        );
        run(&api, "search \"x\"").await.unwrap();
        run(&api, "search \"rock and\" roll --type track")
            .await
            .unwrap();
        assert_eq!(
            api.calls(),
            [
                "search joy division [track,album] 2",
                "search love will [track] 1",
                "search x [track,album,artist,playlist,show,episode] 10",
                "search rock and roll [track] 10",
            ]
        );

        api.clear();
        for bad in [
            "search",
            "search \"\"",
            "search rock and roll", // `and` is an operator, `roll` no command
            "search \"x\" --type song",
            "search \"x\" -n 0",
            "search \"x\" -n 51",
            "search \"x\" -n",
        ] {
            assert!(run(&api, bad).await.is_err(), "{}", bad);
        }
        assert!(api.calls().is_empty());
    }

    #[tokio::test]
    async fn list_and_sinks_expand_containers() {
        let api = FakeApi::default();
        let ids =
            |s: Result<String, String>| s.unwrap().replace("spotify:track:", "").replace('\n', " ");
        assert_eq!(
            ids(run(&api, "search x --type album > list -i").await),
            "b c a"
        );
        assert_eq!(ids(run(&api, "list spotify:show:s -i").await), "b c a");
        assert_eq!(
            ids(run(&api, "search x --type album > head -n 1 -i").await),
            "spotify:album:x"
        );
        run(&api, "search x --type track,album -n 1 > queue_add")
            .await
            .unwrap();
        run(&api, "queue_add spotify:playlist:p").await.unwrap();
        let p = "spotify:playlist:p";
        run(&api, &format!("now > playlist_add {} spotify:show:s", p))
            .await
            .unwrap();
        let calls: Vec<String> = api
            .calls()
            .into_iter()
            .filter(|c| !c.starts_with("search"))
            .collect();
        let added = PlaylistChange::Add {
            playlist: p.to_string(),
            uris: ["a", "b", "c", "a"]
                .iter()
                .map(|id| format!("spotify:track:{}", id))
                .collect(),
        };
        assert_eq!(
            calls,
            [
                "expand spotify:album:x",
                "expand spotify:show:s",
                "expand spotify:album:x",
                "queue_add spotify:track:s0 spotify:track:b spotify:track:c spotify:track:a",
                "expand spotify:playlist:p",
                "queue_add spotify:track:b spotify:track:c spotify:track:a",
                "expand spotify:show:s",
                &format!("{:?}", added),
            ]
        );

        // artists and devices still fail, before any expand
        api.clear();
        for bad in [
            "queue_add spotify:album:y spotify:artist:z",
            "search x --type artist > queue_add",
            "devices > create_playlist --name x",
        ] {
            assert!(run(&api, bad).await.is_err(), "{}", bad);
        }
        assert!(api.calls().iter().all(|c| !c.starts_with("expand")));
    }

    #[tokio::test]
    async fn info_command() {
        let api = FakeApi::default();
        assert_eq!(
            run(&api, "info spotify:track:a").await.unwrap(),
            "\"A\" - Album by Artist\n  uri: spotify:track:a\n  artists: Artist\n  album: Album"
        );
        let out = run(&api, "recent 2 > info --features").await.unwrap();
        let blocks: Vec<&str> = out.split("\n\n").collect();
        assert_eq!(blocks.len(), 2);
        assert!(
            blocks[0].ends_with("  audio features: tempo 120.0 bpm"),
            "{}",
            out
        );
        assert!(
            blocks[1].ends_with("  audio features: tempo 90.0 bpm"),
            "{}",
            out
        );
        api.clear();
        assert!(run(&api, "info spotify:playlist:p").await.is_err());
        assert!(api.calls().iter().all(|c| !c.starts_with("expand")));
        assert!(run(&api, "devices > info")
            .await
            .unwrap()
            .starts_with("Living Room (Computer, active, 40%, device:d1)\n\nPhone"));
        assert_eq!(
            run(&api, "recent 2 > info > list -i").await.unwrap(),
            "spotify:track:a\nspotify:track:b"
        );
    }

    #[tokio::test]
    async fn closest_command() {
        let api = FakeApi::default();
        let ids =
            |s: Result<String, String>| s.unwrap().replace("spotify:track:", "").replace('\n', " ");
        let p = "list spotify:playlist:p"; // b c a
        assert_eq!(
            ids(run(
                &api,
                &format!("{} > closest spotify:track:a --skip-missing -i", p)
            )
            .await),
            "a b"
        );
        assert_eq!(
            ids(run(&api, &format!("{} > closest spotify:track:a -i", p)).await),
            "c a b"
        );
        let long = run(
            &api,
            &format!("{} > closest spotify:track:a --skip-missing -l", p),
        )
        .await
        .unwrap();
        assert!(
            long.lines().next().unwrap().ends_with("(1.000)"),
            "{}",
            long
        );
        assert_eq!(
            ids(run(
                &api,
                "search x --type track,album -n 1 > closest spotify:track:a -i"
            )
            .await),
            "s0 spotify:album:x"
        );
        assert_eq!(
            ids(run(
                &api,
                &format!(
                    "{} > closest spotify:track:a > filter --similarity 0.9.. -i",
                    p
                )
            )
            .await),
            "c a"
        );
        for bad in [
            "now > closest",
            "now > closest spotify:track:a --focus 0.5",
            "now > closest spotify:track:c --skip-missing",
        ] {
            assert!(run(&api, bad).await.is_err(), "{}", bad);
        }
    }

    #[tokio::test]
    async fn similarity_command() {
        let api = FakeApi::default();
        let (a, b, c) = ("spotify:track:a", "spotify:track:b", "spotify:track:c");
        let sim = |s: &str| format!("similarity {}", s);
        assert_eq!(
            run(&api, &sim(&format!("{} {}", a, a))).await.unwrap(),
            "1.000"
        );
        assert_eq!(
            run(&api, &sim(&format!("{} {} --missing", a, b)))
                .await
                .unwrap(),
            "0.786 (0 of 2 tracks without audio features)"
        );
        assert_eq!(
            run(&api, &format!("recent 2 > {} --missing", sim(c)))
                .await
                .unwrap(),
            "1.000 (1 of 3 tracks without audio features)"
        );
        let ab = 0.08 * 0.25 / 0.28 + 0.2 / 0.28;
        assert_eq!(
            run(&api, &format!("recent 2 > {} {}", sim(a), b))
                .await
                .unwrap(),
            format!("{:.3}", (2.0 + 2.0 * ab) / 4.0)
        );
        assert_eq!(
            run(&api, &format!("recent 2 > {} > list -i", sim(a)))
                .await
                .unwrap(),
            "spotify:track:a\nspotify:track:b"
        );
        assert_eq!(
            run(
                &api,
                "search x --type track,album -n 1 > similarity spotify:track:s0"
            )
            .await
            .unwrap(),
            "1.000"
        );
        for bad in [
            "similarity spotify:track:a".to_string(),
            "now > similarity".to_string(),
            format!("recent 2 > {} --skip-missing", sim(c)),
            format!("{} {} --focus x", sim(a), b),
        ] {
            assert!(run(&api, &bad).await.is_err(), "{}", bad);
        }
    }

    #[tokio::test]
    async fn shuffle_command() {
        let api = FakeApi::default();
        let sorted = |s: Result<String, String>| {
            let mut ids: Vec<String> = s.unwrap().lines().map(String::from).collect();
            ids.sort();
            ids.join(" ").replace("spotify:track:", "")
        };
        // recent 4 = a b c a, every method keeps every item
        for method in [
            "",
            "--by uniform",
            "--by balanced",
            "--by familiar",
            "--by fresh",
        ] {
            assert_eq!(
                sorted(run(&api, &format!("recent 4 > shuffle {} -i", method)).await),
                "a a b c",
                "{}",
                method
            );
        }
        let stats = "play_stats spotify:track:a spotify:track:b spotify:track:c";
        assert_eq!(api.calls(), [stats, stats, stats, stats]);

        api.clear();
        assert_eq!(
            sorted(run(&api, "shuffle spotify:playlist:p --by uniform -i").await),
            "a b c"
        );
        assert_eq!(api.calls(), ["expand spotify:playlist:p"]);

        api.clear();
        let err = run(&api, "now > shuffle --by random").await.unwrap_err();
        assert!(err.contains("balanced"), "{}", err);
        assert!(run(&api, "now > shuffle --by").await.is_err());
        assert!(api.calls().is_empty());
    }

    #[tokio::test]
    async fn head_tail() {
        let api = FakeApi::default();
        let ids =
            |s: Result<String, String>| s.unwrap().replace("spotify:track:", "").replace('\n', " ");
        // recent 4 = a b c a
        assert_eq!(ids(run(&api, "recent 4 > head -n 2 -i").await), "a b");
        assert_eq!(ids(run(&api, "recent 4 > tail -n 3 -i").await), "b c a");
        assert_eq!(ids(run(&api, "recent 4 > tail -n 9 -i").await), "a b c a");
        assert_eq!(ids(run(&api, "recent 4 > head -n 0 -i").await), "");
        assert_eq!(ids(run(&api, "recent 4 > head -i").await), "a b c a");
        assert_eq!(
            ids(run(&api, "now > tail spotify:playlist:p -n 2 -i").await),
            "c a"
        );
        assert!(run(&api, "now > head -n x").await.is_err());
        assert!(run(&api, "now > head -n -1").await.is_err());
    }

    #[tokio::test]
    async fn errors_stop_the_line() {
        let api = FakeApi {
            fail_recent: true,
            ..Default::default()
        };
        assert_eq!(
            run(&api, "recent 2 > queue_add").await.unwrap_err(),
            "Error: recent failed"
        );
        assert!(run(&api, "recent 2 | now > queue_add").await.is_err());
        assert!(run(&api, "devices > queue_add").await.is_err());
        assert!(run(&api, "now > play").await.is_err());
        assert!(run(&api, "play > now").await.is_err());
        assert!(run(&api, "recent 0").await.is_err());
        assert!(run(&api, "now > repeat").await.is_err());
        assert!(api.calls().is_empty());

        assert_eq!(run(&api, "next 2").await.unwrap(), "ran next");
        assert_eq!(run(&api, "repeat one").await.unwrap(), "ran repeat");
        assert_eq!(api.calls(), ["next 2", "repeat one"]);
    }

    #[tokio::test]
    async fn recent_count() {
        let api = FakeApi::default();
        let two = run(&api, "recent 2 -i").await.unwrap();
        assert_eq!(two.lines().count(), 2);
        assert_eq!(run(&api, "recent -n 2 -i").await.unwrap(), two);
        for bad in ["-n 0", "-n 51", "-n x", "-n", "3 -n 2", "2 3"] {
            assert!(run(&api, &format!("recent {}", bad)).await.is_err());
        }
    }

    #[tokio::test]
    async fn list_sort_unique_filter() {
        let api = FakeApi::default();
        let ids =
            |s: Result<String, String>| s.unwrap().replace("spotify:track:", "").replace('\n', " ");
        let p = "spotify:playlist:p";

        assert_eq!(ids(run(&api, &format!("list {} -i", p)).await), "b c a");
        assert_eq!(
            run(&api, "list spotify:track:x").await.unwrap(),
            "\"X\" - Album by Artist"
        );
        assert_eq!(ids(run(&api, "now > list spotify:track:x -i").await), "a x");
        assert_eq!(ids(run(&api, "recent 4 > unique -i").await), "a b c");
        assert_eq!(
            ids(run(&api, "sort spotify:track:b spotify:track:a --desc -i").await),
            "b a"
        );

        api.clear();
        assert_eq!(
            ids(run(&api, &format!("list {} > sort --by tempo -i", p)).await),
            "b a c"
        );
        assert_eq!(
            api.calls(),
            [format!("expand {}", p), "audio_features 3".to_string()]
        );
        assert_eq!(
            ids(run(&api, &format!("list {} > sort --by tempo --desc -i", p)).await),
            "a b c"
        );
        assert_eq!(
            ids(run(&api, &format!("list {} > filter --tempo 100.. -i", p)).await),
            "a"
        );
        assert_eq!(
            ids(run(&api, "recent 4 > filter --name a --explicit false -i").await),
            ""
        );
        assert_eq!(ids(run(&api, "recent 4 > filter --name A -i").await), "a a");

        let err = |s: Result<String, String>| s.unwrap_err();
        assert!(err(run(&api, "list spotify:artist:z").await).contains("can't use"));
        assert!(err(run(&api, "now > sort --by bogus").await).contains("tempo"));
        assert!(err(run(&api, "now > filter --tempo").await).contains("needs a value"));
        assert!(err(run(&api, "now > filter").await).contains("needs a key"));
        assert!(err(run(&api, "now > filter --tempo fast").await).contains("bad value"));
    }
}
