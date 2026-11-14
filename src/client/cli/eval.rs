use crate::client::cli::formatter;
use crate::client::cli::parser::{CommandNode, Expr, Op};
use crate::client::core::items::{self, Item};
use log::debug;
use std::collections::HashMap;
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

const COMMANDS: &[(&str, Kind, &[&str])] = &[
    ("now", Kind::Source, &[]),
    ("recent", Kind::Source, &[]),
    ("queue", Kind::Source, &[]),
    ("devices", Kind::Source, &[]),
    ("queue_add", Kind::Sink, &[]),
    ("device", Kind::Sink, &[]),
    ("play", Kind::Action, &[]),
    ("pause", Kind::Action, &[]),
    ("next", Kind::Action, &[]),
    ("previous", Kind::Action, &[]),
    ("volume", Kind::Action, &[]),
];

const OUTPUT_FLAGS: &[&str] = &["-i", "-h", "-l"];

fn kind(name: &str) -> Option<Kind> {
    return COMMANDS.iter().find(|c| c.0 == name).map(|c| c.1);
}

pub fn command_flags() -> HashMap<String, Vec<String>> {
    return COMMANDS
        .iter()
        .map(|(name, kind, own)| {
            let mut flags: Vec<String> = own.iter().map(|f| f.to_string()).collect();
            if *kind != Kind::Action {
                flags.extend(OUTPUT_FLAGS.iter().map(|f| f.to_string()));
            }
            (name.to_string(), flags)
        })
        .collect();
}

#[allow(async_fn_in_trait)]
pub trait PlayerApi {
    async fn now(&mut self) -> Result<Vec<Item>, String>;
    async fn recent(&mut self, n: u8) -> Result<Vec<Item>, String>;
    async fn queue(&mut self) -> Result<Vec<Item>, String>;
    async fn devices(&mut self) -> Result<Vec<Item>, String>;
    async fn queue_add(&mut self, uris: &[String]) -> Result<String, String>;
    async fn transfer(&mut self, device_id: &str, name: &str) -> Result<String, String>;
    async fn action(&mut self, name: &str, args: &[String]) -> Option<String>;
}

pub async fn eval<A: PlayerApi>(api: &mut A, expr: &Expr) -> Result<String, String> {
    if let Expr::Command(cmd) = expr {
        if kind(&cmd.name) == Some(Kind::Action) {
            return Ok(api
                .action(&cmd.name, &plain_args(cmd))
                .await
                .unwrap_or_default());
        }
    }
    check_no_actions(expr)?;

    let mut messages = Vec::new();
    let items = eval_expr(api, expr, Vec::new(), &mut messages).await?;

    let last = last_command(expr);
    if kind(&last.name) == Some(Kind::Sink) {
        return Ok(messages.join("\n"));
    }
    return Ok(format_items(&items, output_flag(last)));
}

fn check_no_actions(expr: &Expr) -> Result<(), String> {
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

fn eval_expr<'a, A: PlayerApi>(
    api: &'a mut A,
    expr: &'a Expr,
    input: Vec<Item>,
    messages: &'a mut Vec<String>,
) -> Pin<Box<dyn Future<Output = Result<Vec<Item>, String>> + 'a>> {
    Box::pin(async move {
        match expr {
            Expr::Command(cmd) => run_command(api, cmd, input, messages).await,
            Expr::Binary(Op::Pipe, lhs, rhs) => {
                let left = eval_expr(api, lhs, input, messages).await?;
                eval_expr(api, rhs, left, messages).await
            }

            // both operands get same input
            Expr::Binary(op, lhs, rhs) => {
                let left = eval_expr(api, lhs, input.clone(), messages).await?;
                let right = eval_expr(api, rhs, input, messages).await?;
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
    api: &mut A,
    cmd: &CommandNode,
    input: Vec<Item>,
    messages: &mut Vec<String>,
) -> Result<Vec<Item>, String> {
    let args = plain_args(cmd);
    debug!("Evaluating command {} with args {:?}", cmd.name, args);

    match cmd.name.as_str() {
        "now" => Ok(items::cat(input, api.now().await?)),
        "recent" => {
            let n = match args.first() {
                None => 20,
                Some(n) => match n.parse::<u8>() {
                    Ok(n) if (1..=50).contains(&n) => n,
                    _ => return Err("Error: recent takes a number from 1 to 50".to_string()),
                },
            };
            Ok(items::cat(input, api.recent(n).await?))
        }
        "queue" => Ok(items::cat(input, api.queue().await?)),
        "devices" => Ok(items::cat(input, api.devices().await?)),
        "queue_add" => {
            let mut all = input;
            all.extend(args.iter().map(|uri| Item::new(uri, None)));
            if let Some(bad) = all.iter().find(|i| !i.is_playable()) {
                return Err(format!("Error: queue_add can't queue {}", bad.id));
            }
            let uris: Vec<String> = all.iter().map(|i| i.id.clone()).collect();
            messages.push(api.queue_add(&uris).await?);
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

async fn find_device<A: PlayerApi>(api: &mut A, wanted: &str) -> Result<(String, String), String> {
    let devices = api.devices().await?;
    let wanted_id = device_id(wanted);
    return devices
        .iter()
        .find(|d| device_name(d) == wanted || device_id(&d.id) == wanted_id)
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

fn plain_args(cmd: &CommandNode) -> Vec<String> {
    return cmd
        .args
        .iter()
        .filter(|a| !a.is_flag())
        .map(|a| a.text.clone())
        .collect();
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
        _ => formatter::print_track_episode_pretty(data, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::cli::parser::{parse, tokenize, verify_flags};
    use serde_json::json;
    use std::collections::HashSet;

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
    struct FakeApi {
        fail_recent: bool,
        calls: Vec<String>,
    }

    impl PlayerApi for FakeApi {
        async fn now(&mut self) -> Result<Vec<Item>, String> {
            return Ok(vec![track("a")]);
        }
        async fn recent(&mut self, n: u8) -> Result<Vec<Item>, String> {
            if self.fail_recent {
                return Err("Error: recent failed".to_string());
            }
            return Ok(["a", "b", "c", "a"]
                .iter()
                .take(n as usize)
                .map(|id| track(id))
                .collect());
        }
        async fn queue(&mut self) -> Result<Vec<Item>, String> {
            return Ok(vec![track("b"), track("d")]);
        }
        async fn devices(&mut self) -> Result<Vec<Item>, String> {
            return Ok(vec![device("d1", "Living Room"), device("d2", "Phone")]);
        }
        async fn queue_add(&mut self, uris: &[String]) -> Result<String, String> {
            self.calls.push(format!("queue_add {}", uris.join(" ")));
            return Ok(format!("Added {} to queue.", uris.len()));
        }
        async fn transfer(&mut self, device_id: &str, name: &str) -> Result<String, String> {
            self.calls.push(format!("transfer {}", device_id));
            return Ok(format!("Changing playback device to {}", name));
        }
        async fn action(&mut self, name: &str, args: &[String]) -> Option<String> {
            self.calls
                .push(format!("{} {}", name, args.join(" ")).trim().to_string());
            return Some(format!("ran {}", name));
        }
    }

    async fn run(api: &mut FakeApi, input: &str) -> Result<String, String> {
        let flags = command_flags();
        let commands: HashSet<String> = flags.keys().cloned().collect();
        let expr = parse(&tokenize(input).unwrap(), &commands).map_err(|e| e.to_string())?;
        verify_flags(&expr, &flags).map_err(|e| e.to_string())?;
        return eval(api, &expr).await;
    }

    #[tokio::test]
    async fn output_formats() {
        let mut api = FakeApi::default();
        assert_eq!(
            run(&mut api, "recent 2").await.unwrap(),
            "\"A\" - Album by Artist\n\"B\" - Album by Artist"
        );
        assert_eq!(
            run(&mut api, "recent 2 -i").await.unwrap(),
            "spotify:track:a\nspotify:track:b"
        );
        assert_eq!(
            run(&mut api, "devices -i").await.unwrap(),
            "device:d1\ndevice:d2"
        );
        assert_eq!(
            run(&mut api, "devices").await.unwrap(),
            "Living Room\nPhone"
        );
        assert_eq!(
            run(&mut api, "devices -l").await.unwrap().lines().next(),
            Some("Living Room (Computer, active, 40%, device:d1)")
        );
        // only the last command's flag matters
        assert_eq!(
            run(&mut api, "now -l > now -i").await.unwrap(),
            "spotify:track:a\nspotify:track:a"
        );
    }

    #[tokio::test]
    async fn set_operators_and_pipes() {
        let mut api = FakeApi::default();
        let ids = |s: Result<String, String>| s.unwrap().replace('\n', " ");
        // recent 4 = a b c a, queue = b d
        assert_eq!(
            ids(run(&mut api, "recent 4 | queue -i").await),
            "spotify:track:a spotify:track:b spotify:track:c spotify:track:a spotify:track:d"
        );
        assert_eq!(
            ids(run(&mut api, "recent 4 & queue -i").await),
            "spotify:track:b"
        );
        assert_eq!(
            ids(run(&mut api, "recent 4 minus now -i").await),
            "spotify:track:b spotify:track:c spotify:track:a"
        );
        assert_eq!(
            ids(run(&mut api, "now > queue -i").await),
            "spotify:track:a spotify:track:b spotify:track:d"
        );
    }

    #[tokio::test]
    async fn sinks() {
        let mut api = FakeApi::default();
        assert_eq!(
            run(&mut api, "recent 2 > queue_add").await.unwrap(),
            "Added 2 to queue."
        );
        assert_eq!(
            run(&mut api, "devices > device").await.unwrap(),
            "Changing playback device to Living Room"
        );
        run(&mut api, "device Phone").await.unwrap();
        run(&mut api, "device device:d1").await.unwrap();
        run(&mut api, "device d2").await.unwrap();
        assert_eq!(
            api.calls,
            [
                "queue_add spotify:track:a spotify:track:b",
                "transfer d1",
                "transfer d2",
                "transfer d1",
                "transfer d2"
            ]
        );
        assert!(run(&mut api, "device Kitchen").await.is_err());
    }

    #[tokio::test]
    async fn errors_stop_the_line() {
        let mut api = FakeApi {
            fail_recent: true,
            ..Default::default()
        };
        assert_eq!(
            run(&mut api, "recent 2 > queue_add").await.unwrap_err(),
            "Error: recent failed"
        );
        assert!(run(&mut api, "recent 2 | now > queue_add").await.is_err());
        assert!(run(&mut api, "devices > queue_add").await.is_err());
        assert!(run(&mut api, "now > play").await.is_err());
        assert!(run(&mut api, "play > now").await.is_err());
        assert!(run(&mut api, "recent 0").await.is_err());
        assert!(api.calls.is_empty());

        assert_eq!(run(&mut api, "next 2").await.unwrap(), "ran next");
        assert_eq!(api.calls, ["next 2"]);
    }
}
