// a line that is evaluated while it is edited (the gui's pipeline view).
// the output of each step is kept, so a change only runs the steps from the first changed one
use crate::client::cli::eval::{
    as_action, check_no_actions, eval, eval_expr, has_sink, pipe_steps, PlayerApi, Step,
};
use crate::client::cli::parser::Expr;

#[derive(Debug, Default)]
pub struct Preview {
    steps: Vec<Step>,
}

impl Preview {
    // after an error these are the steps before the one that failed
    pub fn steps(&self) -> &[Step] {
        return &self.steps;
    }

    pub fn clear(&mut self) {
        self.steps.clear();
    }

    // shows what the line gives, never runs sinks or actions
    pub async fn update<A: PlayerApi>(&mut self, api: &A, expr: &Expr) -> Result<(), String> {
        if as_action(expr).is_some() {
            return Ok(());
        }
        check_no_actions(expr)?;
        let from = self.unchanged(&pipe_steps(expr));
        self.advance(api, expr, from, false).await?;
        return Ok(());
    }

    // runs the line
    pub async fn run<A: PlayerApi>(&mut self, api: &A, expr: &Expr) -> Result<Vec<String>, String> {
        if as_action(expr).is_some() {
            return Ok(eval(api, expr).await?.messages);
        }
        check_no_actions(expr)?;
        let steps = pipe_steps(expr);
        let sink = steps.iter().position(|s| has_sink(s));
        let from = self.unchanged(&steps).min(sink.unwrap_or(steps.len()));
        return self.advance(api, expr, from, true).await;
    }

    // number of steps at the start that are the same as the kept ones
    fn unchanged(&self, steps: &[&Expr]) -> usize {
        return self
            .steps
            .iter()
            .zip(steps)
            .take_while(|(kept, step)| kept.expr == ***step)
            .count();
    }

    // keeps the first `from` steps and evaluates the others
    async fn advance<A: PlayerApi>(
        &mut self,
        api: &A,
        expr: &Expr,
        from: usize,
        run_sinks: bool,
    ) -> Result<Vec<String>, String> {
        self.steps.truncate(from);
        let mut messages = Vec::new();
        for step in pipe_steps(expr).into_iter().skip(from) {
            let input = self.steps.last().map_or(Vec::new(), |s| s.items.clone());
            // pushed only when done, so an error or a dropped future leaves valid steps
            let items = eval_expr(api, step, input, &mut messages, run_sinks).await?;
            self.steps.push(Step {
                expr: step.clone(),
                items,
            });
        }
        return Ok(messages);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::cli::eval::parse_line;
    use crate::client::cli::eval::tests::FakeApi;

    // the ids of each step, e.g. ["b c a", "a"]
    fn shown(preview: &Preview) -> Vec<String> {
        return preview
            .steps()
            .iter()
            .map(|s| {
                let ids = s.items.iter().map(|i| i.id.rsplit(':').next().unwrap());
                ids.collect::<Vec<_>>().join(" ")
            })
            .collect();
    }

    async fn update(preview: &mut Preview, api: &FakeApi, line: &str) -> Result<(), String> {
        return preview.update(api, &parse_line(line).unwrap()).await;
    }

    #[tokio::test]
    async fn runs_only_changed_steps() {
        let api = FakeApi::default();
        let mut preview = Preview::default();
        let list = "list spotify:playlist:p";
        update(&mut preview, &api, &format!("{} > sort > head -n 2", list))
            .await
            .unwrap();
        assert_eq!(shown(&preview), ["b c a", "a b c", "a b"]);
        assert_eq!(api.calls(), ["expand spotify:playlist:p"]);

        // later step changed, step added, steps removed: the list is not fetched again
        api.clear();
        for (rest, expected) in [
            ("> sort > head -n 1", vec!["b c a", "a b c", "a"]),
            (
                "> sort --desc > head -n 1 > unique",
                vec!["b c a", "c b a", "c", "c"],
            ),
            ("", vec!["b c a"]),
        ] {
            update(&mut preview, &api, &format!("{} {}", list, rest))
                .await
                .unwrap();
            assert_eq!(shown(&preview), expected);
        }
        assert!(api.calls().is_empty());

        preview.clear();
        update(&mut preview, &api, list).await.unwrap();
        assert_eq!(api.calls(), ["expand spotify:playlist:p"]);
    }

    #[tokio::test]
    async fn sinks_and_actions_only_run_on_run() {
        let api = FakeApi::default();
        let mut preview = Preview::default();
        let line = "recent 4 > shuffle --by uniform > queue_add > head -n 1";
        for line in [line, "recent 4 | (now > queue_add)", "next 2", line] {
            update(&mut preview, &api, line).await.unwrap();
        }
        assert!(api.calls().is_empty());

        // the queue gets the shuffled order that was shown, each time
        let uris: Vec<String> = preview.steps()[1]
            .items
            .iter()
            .map(|i| i.id.clone())
            .collect();
        let expr = parse_line(line).unwrap();
        for _ in 0..2 {
            let messages = preview.run(&api, &expr).await.unwrap();
            assert_eq!(messages, ["Added 4 to queue."]);
        }
        let queued = format!("queue_add {}", uris.join(" "));
        assert_eq!(api.calls(), [queued.clone(), queued]);

        // showing the line again after a run does not run it
        api.clear();
        update(&mut preview, &api, line).await.unwrap();
        assert!(api.calls().is_empty());

        let next = parse_line("next 2").unwrap();
        assert_eq!(preview.run(&api, &next).await.unwrap(), ["ran next"]);
        assert_eq!(preview.steps().len(), 4);
    }

    #[tokio::test]
    async fn keeps_steps_before_an_error() {
        let api = FakeApi::default();
        let mut preview = Preview::default();
        assert!(
            update(&mut preview, &api, "recent 2 > sort --by bogus > head")
                .await
                .is_err()
        );
        assert_eq!(shown(&preview), ["a b"]);
        assert!(update(&mut preview, &api, "now > play").await.is_err());
    }
}
