//! An event clock for an offline-capable Shrapnel app. The host authenticates
//! actors and stamps elapsed milliseconds. No I/O or wall clock enters replay.
use super::{
    Clock, Decision, FORMAT, Kind, MAX_RUN_BYTES, MAX_STEPS, Player, Projection, Row, Run, State,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub action: String,
    pub players: u8,
    pub duration_ms: u32,
    pub min_gap_ms: u32,
    /// When the round is, for a program that asks for the date. Everybody in
    /// the room has the same one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub player: u8,
    pub ms: u32,
    pub fields: Row,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Replacement {
    pub ms: u32,
    pub fields: Row,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fork {
    pub player: u8,
    pub from: u32,
    pub until: u32,
    pub replacements: Vec<Replacement>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct View<'a> {
    pub count: usize,
    pub metrics: &'a BTreeMap<String, i64>,
    pub facts: &'a BTreeMap<String, Vec<Value>>,
}

struct Point {
    state: State,
    projection: Projection,
}

/// The only exportable state is an ordinary Shrapnel run. Points share
/// immutable table nodes and are disposable, local indexes into that run.
pub struct Timeline {
    player: Arc<Player>,
    settings: Settings,
    run: Run,
    points: Vec<Arc<Point>>,
    bytes: usize,
}

impl Input {
    fn decision(self, settings: &Settings) -> Result<Decision> {
        let mut args = self.fields;
        ensure!(
            !args.contains_key("player") && !args.contains_key("ms"),
            "The host supplies player and ms"
        );
        args.insert("player".into(), self.player.into());
        args.insert("ms".into(), self.ms.into());
        Ok(Decision {
            action: settings.action.clone(),
            args,
        })
    }
}

// Only used on already accepted inputs.
fn time(d: &Decision) -> u32 {
    d.args["ms"].as_u64().unwrap() as u32
}

impl Timeline {
    pub fn new(mut player: Player, settings: Settings) -> Result<Self> {
        ensure!(
            settings.clock.is_some() == player.app.uses_clock,
            "{}",
            if player.app.uses_clock {
                "This program asks for the date or rolls dice. Add a clock to the settings, as in {\"now\":\"2026-07-31T14:05:00\"}"
            } else {
                "This program never asks for the date. Leave the clock out of the settings."
            }
        );
        player.seed.clock.clone_from(&settings.clock);
        ensure!((2..=8).contains(&settings.players), "Use 2 to 8 players");
        ensure!(
            settings.duration_ms > 0 && settings.min_gap_ms > 0,
            "Use a positive duration and input gap"
        );
        let action = player
            .app
            .actions
            .get(&settings.action)
            .context("No such live action")?;
        ensure!(
            !action.workflow
                && action.channels.contains("agent")
                && action.channels.contains("web")
                && player.app.effects.is_empty(),
            "Use an effect-free app with a web and agent-visible spark"
        );
        ensure!(
            action
                .params
                .iter()
                .all(|(_, kind)| matches!(kind, Kind::Int)),
            "Realtime input fields must be integers"
        );
        for name in ["ms", "player"] {
            ensure!(
                action
                    .params
                    .iter()
                    .any(|(key, kind)| key == name && matches!(kind, Kind::Int)),
                "The live action needs {name}: Int"
            );
        }
        let run = Run {
            format: FORMAT,
            workspace: player.app.workspace.clone(),
            fingerprint: player.fingerprint.clone(),
            steps: Vec::new(),
            clock: player.seed.clock.clone(),
            others: BTreeMap::new(),
        };
        let projection = player
            .app
            .project_frame(&player.seed, &player.grants, "agent", true)?;
        let point = Point {
            state: player.seed.clone(),
            projection,
        };
        Ok(Self {
            player: Arc::new(player),
            settings,
            bytes: serde_json::to_vec(&run)?.len(),
            run,
            points: vec![Arc::new(point)],
        })
    }

    pub fn run(&self) -> &Run {
        &self.run
    }

    fn view(&self, count: usize) -> View<'_> {
        let p = &self.points[count].projection;
        View {
            count,
            metrics: &p.metrics,
            facts: &p.facts,
        }
    }

    pub fn current(&self) -> View<'_> {
        self.view(self.run.steps.len())
    }

    /// Includes every input accepted through the requested millisecond, in
    /// arrival order, including simultaneous inputs from different players.
    pub fn seek(&self, ms: u32) -> View<'_> {
        self.view(self.run.steps.partition_point(|step| time(step) <= ms))
    }

    pub fn append(&mut self, input: Input) -> Result<View<'_>> {
        self.apply(input.decision(&self.settings)?)?;
        Ok(self.current())
    }

    fn apply(&mut self, decision: Decision) -> Result<()> {
        let config = &self.settings;
        ensure!(decision.action == config.action, "Wrong live action");
        let number = |name: &str| {
            decision
                .args
                .get(name)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .context("Invalid player or clock")
        };
        let ms = number("ms")?;
        let seat = number("player")?;
        ensure!(
            (1..=u32::from(config.players)).contains(&seat),
            "Unknown player"
        );
        ensure!(ms < config.duration_ms, "Round has ended");
        let steps = &self.run.steps;
        ensure!(
            steps.last().is_none_or(|d| time(d) <= ms),
            "Clock moved backwards"
        );
        let own = steps.iter().rev().filter(|d| d.args["player"] == seat);
        if let Some(previous) = own.clone().next() {
            ensure!(ms - time(previous) >= config.min_gap_ms, "Too soon");
        }
        ensure!(
            own.count() < MAX_STEPS / usize::from(config.players),
            "Player input budget reached"
        );
        let size = serde_json::to_vec(&decision)?.len();
        let bytes = self.bytes + size + usize::from(!steps.is_empty());
        ensure!(size <= 1024 && bytes <= MAX_RUN_BYTES, "Input too large");
        let last = self.points.last().unwrap();
        let choice = last
            .projection
            .choices
            .iter()
            .find(|c| c.matches(&decision))
            .context("Input not offered at this checkpoint")?;
        let p = &self.player;
        p.app.validate_fields(choice, &decision)?;
        let mut state = last.state.clone();
        if let Some(clock) = &mut state.clock {
            clock.seed = clock.seed.wrapping_add(1);
        }
        let (state, _) =
            p.app
                .play_step(state, steps.len() as i64 + 2, &decision, "agent", &p.grants)?;
        let projection = p.app.project_frame(&state, &p.grants, "agent", true)?;
        // Nothing is accepted until both the action and its view succeeded.
        self.points.push(Arc::new(Point { state, projection }));
        self.run.steps.push(decision);
        self.bytes = bytes;
        Ok(())
    }

    fn prefix(&self, count: usize) -> Result<Self> {
        let mut run = self.run.clone();
        run.steps.truncate(count);
        Ok(Self {
            player: self.player.clone(),
            settings: self.settings.clone(),
            bytes: serde_json::to_vec(&run)?.len(),
            run,
            points: self.points[..=count].to_vec(),
        })
    }

    /// Revalidate every action into temporary state. A failed import cannot
    /// leave a truncated journal or an attacker-supplied score behind.
    pub fn restore(&mut self, run: Run) -> Result<View<'_>> {
        ensure!(
            run.format == FORMAT
                && run.workspace == self.run.workspace
                && run.fingerprint == self.run.fingerprint,
            "Wrong program or seed"
        );
        ensure!(
            run.clock == self.run.clock,
            "That round was at another moment"
        );
        ensure!(
            run.steps.len() <= MAX_STEPS && serde_json::to_vec(&run)?.len() <= MAX_RUN_BYTES,
            "Run too large"
        );
        let mut next = self.prefix(0)?;
        for step in run.steps {
            next.apply(step)?;
        }
        *self = next;
        Ok(self.current())
    }

    /// Substitute only one actor's inputs in [from, until). Keep every other
    /// input, including future ones. Recheck the entire changed suffix.
    pub fn fork(&self, edit: Fork) -> Result<Self> {
        ensure!(
            (1..=self.settings.players).contains(&edit.player),
            "Unknown player"
        );
        ensure!(
            edit.from < edit.until && edit.until <= self.settings.duration_ms,
            "Invalid fork interval"
        );
        ensure!(
            edit.replacements.len() <= MAX_STEPS / usize::from(self.settings.players),
            "Too many replacements"
        );
        let range = edit.from..edit.until;
        let start = self
            .run
            .steps
            .partition_point(|step| time(step) < edit.from);
        let mut out = self.prefix(start)?;
        let mut new = edit.replacements.into_iter().peekable();
        // Earlier arrivals win ties. Replacing a step at its original time
        // retains its slot, so submitting the same inputs is an identity edit.
        let insert = |out: &mut Self, part: Replacement| -> Result<()> {
            ensure!(
                range.contains(&part.ms),
                "Replacement outside fork interval"
            );
            out.append(Input {
                player: edit.player,
                ms: part.ms,
                fields: part.fields,
            })?;
            Ok(())
        };
        for d in &self.run.steps[start..] {
            let removed = range.contains(&time(d)) && d.args["player"] == edit.player;
            while new
                .peek()
                .is_some_and(|n| n.ms < time(d) || (removed && n.ms == time(d)))
            {
                insert(&mut out, new.next().unwrap())?;
            }
            if !removed {
                out.apply(d.clone())?;
            }
        }
        for part in new {
            insert(&mut out, part)?;
        }
        Ok(out)
    }
}
