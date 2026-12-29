// the steps of a pipeline for the window: what controls a step has, and the tracks it gives.
// gui/src/lib/steps.ts turns changed controls back into text. step_cases.json has examples that
// the tests of both sides use
use crate::library::Row;
use serde::Serialize;
use spt::client::cli::eval::{
    as_action, check_no_actions, has_sink, parse_line, pipe_steps, takes_value, Step,
};
use spt::client::cli::parser::{Arg, CommandNode, Expr};
use std::collections::HashMap;

#[derive(Debug, PartialEq, Serialize)]
pub struct Condition {
    pub key: String,
    pub value: String,
}

// only for a step that the controls can show completely, else Other
#[derive(Debug, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Control {
    List { item: String }, // a uri or a name
    Search { text: String },
    Filter { conditions: Vec<Condition> },
    Sort { by: String, desc: bool },
    Shuffle { by: String },
    Closest { to: String, skip_missing: bool },
    Head { n: usize },
    Tail { n: usize },
    Unique,
    Other,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepView {
    pub text: String,
    pub control: Control,
    // saves or plays something, so the preview skips it
    pub skipped: bool,
}

pub fn parse_pipeline(command: &str) -> Result<Expr, String> {
    // there is no help command in the window
    let expr = parse_line(command).map_err(|e| e.replace(", type help for a list", ""))?;
    if let Some(action) = as_action(&expr) {
        return Err(format!("`{}` doesn't give any tracks", action.name));
    }
    check_no_actions(&expr)?;
    return Ok(expr);
}

pub fn parse(command: &str) -> Result<Vec<StepView>, String> {
    let expr = parse_pipeline(command)?;
    return Ok(pipe_steps(&expr)
        .into_iter()
        .map(|step| StepView {
            text: step.to_string(),
            control: match step {
                Expr::Command(cmd) => control(cmd).unwrap_or(Control::Other),
                Expr::Binary(..) => Control::Other,
            },
            skipped: has_sink(step),
        })
        .collect());
}

// None if the controls can't show some part of the command
fn control(cmd: &CommandNode) -> Option<Control> {
    let mut plain = Vec::new();
    let mut flags: Vec<(&str, &str)> = Vec::new(); // the value is "" for a flag without one
    let mut args = cmd.args.iter();
    while let Some(arg) = args.next() {
        if !arg.is_flag() {
            plain.push(arg);
        } else if takes_value(&cmd.name, &arg.text) {
            flags.push((&arg.text, &args.next()?.text));
        } else {
            flags.push((&arg.text, ""));
        }
    }
    let only = |allowed: &[&str]| flags.iter().all(|(f, _)| allowed.contains(f));
    // the last one counts, as in the evaluator
    let value = |flag: &str| flags.iter().rev().find(|(f, _)| *f == flag).map(|f| f.1);
    let text = |flag: &str, default: &str| value(flag).unwrap_or(default).to_string();

    match cmd.name.as_str() {
        "list" if only(&[]) => {
            return Some(Control::List {
                item: one_item(&plain)?,
            })
        }
        "search" if only(&["--type", "-n"]) && value("--type") == Some("track") => {
            return Some(Control::Search { text: join(&plain) })
        }
        "closest" if only(&["--skip-missing"]) => {
            return Some(Control::Closest {
                to: one_item(&plain)?,
                skip_missing: value("--skip-missing").is_some(),
            })
        }
        _ => {}
    }
    if !plain.is_empty() {
        return None;
    }
    return match cmd.name.as_str() {
        "filter" if !flags.is_empty() && flags.iter().all(|(f, _)| f.starts_with("--")) => {
            Some(Control::Filter {
                conditions: flags
                    .iter()
                    .map(|(flag, value)| Condition {
                        key: flag[2..].to_string(),
                        value: value.to_string(),
                    })
                    .collect(),
            })
        }
        "sort" if only(&["--by", "--desc"]) => Some(Control::Sort {
            by: text("--by", "name"),
            desc: value("--desc").is_some(),
        }),
        "shuffle" if only(&["--by"]) => Some(Control::Shuffle {
            by: text("--by", "balanced"),
        }),
        "head" if only(&["-n"]) => Some(Control::Head {
            n: text("-n", "10").parse().ok()?,
        }),
        "tail" if only(&["-n"]) => Some(Control::Tail {
            n: text("-n", "10").parse().ok()?,
        }),
        "unique" if only(&[]) => Some(Control::Unique),
        _ => None,
    };
}

fn join(args: &[&Arg]) -> String {
    let words: Vec<&str> = args.iter().map(|a| a.text.as_str()).collect();
    return words.join(" ");
}

// the text of the args if they name one item: a uri, a quoted name, or unquoted words
fn one_item(args: &[&Arg]) -> Option<String> {
    let separate = |a: &&Arg| a.quoted || a.text.contains(':');
    if args.is_empty() || (args.len() > 1 && args.iter().any(separate)) {
        return None;
    }
    return Some(join(args));
}

// each track once, and the tracks of each step as positions in that list
#[derive(Debug, PartialEq, Serialize)]
pub struct PipelineResult {
    pub tracks: Vec<Row>,
    pub steps: Vec<Vec<usize>>,
    // why the step after the last one in steps failed
    pub error: Option<String>,
}

impl PipelineResult {
    pub fn new(steps: &[Step], error: Option<String>) -> Self {
        let mut tracks: Vec<Row> = Vec::new();
        let mut positions: HashMap<&str, usize> = HashMap::new();
        let mut lists = Vec::new();
        // from the last step, because steps add data (audio features) to the items
        for step in steps.iter().rev() {
            let list = step.items.iter().map(|item| {
                return *positions.entry(&item.id).or_insert_with(|| {
                    tracks.push(Row::from_item(item));
                    return tracks.len() - 1;
                });
            });
            lists.push(list.collect());
        }
        lists.reverse();
        let error = error.map(|e| e.trim_start_matches("Error: ").to_string());
        return PipelineResult {
            tracks,
            steps: lists,
            error,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use spt::client::cli::parser::Op;
    use spt::client::core::items::Item;
    use spt::client::core::keys::KEYS;

    #[test]
    fn cases_shared_with_the_window() {
        let cases: Value = serde_json::from_str(include_str!("step_cases.json")).unwrap();
        for case in cases["printed"].as_array().unwrap() {
            let text = case["text"].as_str().unwrap();
            let steps = parse(text).unwrap();
            assert_eq!(steps.len(), 1, "{}", text);
            assert_eq!(
                serde_json::to_value(&steps[0].control).unwrap(),
                case["control"]
            );
            assert_eq!(steps[0].text, text);
        }
        let keys: Vec<&str> = KEYS.iter().map(|k| k.name).collect();
        assert_eq!(cases["keys"], json!(keys));
    }

    #[test]
    fn typed_forms() {
        let control = |text: &str| parse(text).unwrap().remove(0).control;
        let list = |item: &str| Control::List {
            item: item.to_string(),
        };
        assert_eq!(control("list night drive"), list("night drive"));
        assert_eq!(control("head"), Control::Head { n: 10 });
        for other in [
            "list spotify:track:a spotify:track:b",
            "list \"a\" \"b\"",
            "list",
            "list a | list b",
            "search abba",
            "filter spotify:track:a --tempo 90..",
            "head -n x",
            "sort --by tempo -i",
            "recent 5",
        ] {
            assert_eq!(control(other), Control::Other, "{}", other);
        }
    }

    #[test]
    fn steps_and_errors() {
        let steps = parse("recent 5 > (unique > head) then queue_add").unwrap();
        let texts: Vec<&str> = steps.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["recent 5", "unique", "head", "queue_add"]);
        let skipped: Vec<bool> = steps.iter().map(|s| s.skipped).collect();
        assert_eq!(skipped, [false, false, false, true]);

        let error = |text: &str| parse(text).unwrap_err();
        assert_eq!(error("nope"), "Error: Unknown command `nope`");
        assert_eq!(error("pause"), "`pause` doesn't give any tracks");
        assert!(error("now > pause").contains("can't be used with operators"));
    }

    #[test]
    fn result_has_each_track_once() {
        let item = |id: &str, tempo: Option<f64>| {
            Item::new(
                id,
                Some(json!({"name": id, "audio_features": {"tempo": tempo}})),
            )
        };
        let step = |items: Vec<Item>| Step {
            expr: parse_line("now").unwrap(),
            items,
        };
        let steps = [
            step(vec![item("a", None), item("b", None), item("a", None)]),
            step(vec![item("b", Some(99.0))]),
        ];
        let result = PipelineResult::new(&steps, Some("Error: no".to_string()));
        assert_eq!(result.steps, [vec![1, 0, 1], vec![0]]);
        assert_eq!(result.tracks.len(), 2);
        assert_eq!(result.tracks[0].tempo, Some(99.0));
        assert_eq!(result.error.as_deref(), Some("no"));
    }

    // steps are joined with > in the window, so no step may be a pipe itself
    #[test]
    fn joined_steps_give_the_same_line() {
        for line in [
            "now | recent > unique",
            "now > (recent > unique) > head",
            "now & recent",
        ] {
            let texts: Vec<String> = parse(line).unwrap().into_iter().map(|s| s.text).collect();
            let joined = parse_pipeline(&texts.join(" > ")).unwrap();
            assert!(pipe_steps(&joined)
                .iter()
                .all(|s| !matches!(s, Expr::Binary(Op::Pipe, _, _))));
            assert_eq!(pipe_steps(&joined).len(), texts.len());
        }
    }
}
