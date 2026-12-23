//! Turn a case into a drill, and prove that it tells the two versions apart.
use super::*;
use crate::{language::Definition, runtime::calendar};

/// One value as it would be written in a drill, or nothing if it cannot be.
fn literal(program: &Program, kind: &Kind, value: &Value) -> Option<String> {
    match kind {
        Kind::Int | Kind::Bool => Some(value.to_string()),
        Kind::Text => Some(match value.as_str()? {
            text if text.contains('{') => format!("raw {}", json!(text)),
            text => json!(text).to_string(),
        }),
        Kind::Named(name) => match program.types.get(name)? {
            Definition::Enum(_) => Some(format!("{name}.{}", value.as_str()?)),
            Definition::Struct(fields) => {
                let each = fields.iter().map(|(name, kind)| {
                    let value = literal(program, kind, value.get(name)?)?;
                    Some(format!("{name}: {value}"))
                });
                let each: Option<Vec<_>> = each.collect();
                Some(format!("{name} {{ {} }}", each?.join(", ")))
            }
        },
        Kind::Date | Kind::Time | Kind::DateTime => {
            value.as_str().and_then(calendar::typed).map(str::to_owned)
        }
        Kind::Optional(_) if value.is_null() => Some("none".into()),
        Kind::Optional(kind) => literal(program, kind, value),
        Kind::Vector(kind) => {
            let each = value.as_array()?.iter();
            let each: Option<Vec<_>> = each.map(|value| literal(program, kind, value)).collect();
            Some(format!("[{}]", each?.join(", ")))
        }
        Kind::Revision | Kind::Row(_) | Kind::Tally(_) | Kind::Nothing => None,
    }
}

pub(super) enum Proof {
    /// Text to paste into the app.
    New(String),
    /// The title of a drill in the new app that already tells them apart.
    Known(String),
}

impl Hunt<'_> {
    /// A drill that the new program passes and the old one fails. Nothing is
    /// returned unless running it on both shows exactly that.
    pub(super) fn drill(&self, case: &Case) -> Option<Proof> {
        let (_, _, old, new) = self.walk(&case.path, case.class)?;
        let program = &self.to.program;
        let call = |name: &str, fields: &crate::language::Fields, args: &Row| {
            let args: Option<Vec<_>> = fields
                .iter()
                .map(|(key, kind)| literal(program, kind, args.get(key)?))
                .collect();
            Some(format!("{name}({})", args?.join(", ")))
        };
        let mut here = self.start.clone();
        let mut lines = vec![];
        // Somebody can let it look on another day than drills begin with.
        let moment = self.to.moment.as_ref().map(|clock| &*clock.now);
        if let Some(now) = moment.filter(|now| *now != Clock::fixed().now) {
            lines.push(match now.strip_suffix("T09:00:00") {
                Some(day) => format!("today {day}"),
                None => format!("now {}", calendar::typed(now)?),
            });
        }
        let mut title = String::new();
        let mut earlier: Vec<String> = vec![];
        let mut draft = None;
        // Who the drill has as `me` so far, if it named somebody. Until then a
        // device makes its own calls.
        let mut me = &self.people.list[0];
        let mut named = false;
        for (index, act) in case.path.iter().enumerate() {
            let last = index + 1 == case.path.len();
            if !title.is_empty() && !earlier.contains(&title) {
                earlier.push(title.clone());
            }
            match act {
                Move::Look { .. } => return None,
                Move::Call { by, decision } => {
                    let caller = self.people.caller(*by);
                    if me != caller && (named || by.is_some()) {
                        (me, named) = (caller, true);
                        lines.push(format!("me {}", json!(me.id)));
                    }
                    let decision = self.to.fit_call(decision)?;
                    let name = &decision.action;
                    let params = program.takes(program.drilled_from(name), name)?;
                    title = call(name, params, &decision.args)?;
                    lines.push(format!("call {title}"));
                }
                Move::Approve => {
                    if last {
                        title = format!("approving {}", draft.take()?);
                    }
                    if last && matches!(new, Turn::Refused { .. }) {
                        lines.push("expect stale".into());
                    } else {
                        lines.push("approve".into());
                    }
                }
                Move::Choose { by, decision, .. } => {
                    let (agent, actor) = (self.people.agent(*by), &self.people.list[*by]);
                    let role = if agent { "agent" } else { "human" };
                    if !agent && me != actor {
                        (me, named) = (actor, true);
                        lines.push(format!("me {}", json!(me.id)));
                    }
                    let page = self.to.look(&here.new.state, actor);
                    let (_, decision) = self.to.fit(&page, decision)?;
                    let action = program.actions.get(&decision.action)?;
                    title = call(&decision.action, &action.params, &decision.args)?;
                    if agent || action.proposal {
                        draft = Some(title.clone());
                    }
                    lines.push(format!("{role} {title}"));
                }
            }
            if !last {
                let (old, new) = self.act(&here, act);
                here = self.advance(&here, act, old.done()?, new.done()?)?;
            }
        }
        let result = match &new {
            // A drill must not ask for a mistake.
            Turn::Absent | Turn::Refused { fault: Some(_), .. } => return None,
            Turn::Seen(answer) => {
                let Some(Move::Call { decision, .. }) = case.path.last() else {
                    return None;
                };
                let gives = &program.functions[&decision.action].output;
                let gives = literal(program, gives.as_ref()?, &answer.elements[0]["gives"])?;
                lines.pop();
                lines.push(format!("expect {title} == {gives}"));
                "gives something else"
            }
            Turn::Refused { reason, stale, .. } => {
                if !stale {
                    lines
                        .last_mut()?
                        .push_str(&format!(" expect blocked {}", json!(reason)));
                }
                "is refused"
            }
            Turn::Done(done) => {
                let waits = done.kind == "proposed";
                if waits {
                    lines.push("expect pending".into());
                    for effect in done.entry.effects.iter().filter(|effect| effect.preview) {
                        let fields = program.effects.get(&effect.effect)?;
                        let preview = call(&effect.effect, fields, &effect.args)?;
                        lines.push(format!("expect preview {preview}"));
                    }
                    lines.push("approve".into());
                }
                let gave = old.done().and_then(|old| old.gives.as_ref());
                if let Some(gives) = &done.gives
                    && gave != Some(gives)
                    && let Some(Move::Call { decision, .. }) = case.path.last()
                {
                    let kind = program.actions[&decision.action].output.as_ref()?;
                    lines.push(format!("expect gives {}", literal(program, kind, gives)?));
                }
                let looks = self.people.looks(&here.new, case.path.last()?);
                if looks != me {
                    lines.push(format!("me {}", json!(looks.id)));
                }
                let before = self.to.look(&here.new.state, looks).metrics.clone();
                let mut checks = 0;
                for (name, value) in &done.metrics {
                    let differs = case.detail["metrics"]
                        .as_array()
                        .is_some_and(|list| list.iter().any(|item| item["metric"] == **name));
                    if differs || before.get(name) != Some(value) {
                        lines.push(format!("expect {} == {value}", json!(name)));
                        checks += 1;
                    }
                }
                if checks == 0 && !waits && program.screen.is_some() {
                    lines.push("expect clear".into());
                }
                if waits {
                    "waits for a second person"
                } else {
                    "goes through"
                }
            }
        };
        let mut name = format!("{title} {result}");
        if self.covers(&name) {
            return Some(Proof::Known(name));
        }
        // Another drill can have this title and be about something else.
        if self.taken(&name) && !earlier.is_empty() {
            name = format!("{name} after {}", earlier.join(" and "));
        }
        let name = self.untaken(name);
        let title = json!(name).to_string();
        let drill = if program.uses_layout {
            format!("drill {title}:\n    {}\n", lines.join("\n    "))
        } else {
            format!(
                "  scenario {title} {{\n    {}\n  }}\n",
                lines.join("\n    ")
            )
        };
        (self.passes(self.to, &drill, &title) && !self.passes(self.from, &drill, &title))
            .then_some(Proof::New(drill))
    }

    fn taken(&self, title: &str) -> bool {
        let mut programs = [self.from, self.to].into_iter();
        programs.any(|app| app.program.scenarios.contains_key(title))
    }

    fn untaken(&self, title: String) -> String {
        if !self.taken(&title) {
            return title;
        }
        let mut more = (2..).map(|n| format!("{title} ({n})"));
        more.find(|title| !self.taken(title)).unwrap_or(title)
    }

    /// Whether the new app has a drill of this name that the old one fails.
    fn covers(&self, title: &str) -> bool {
        let program = &self.to.program;
        if !program.scenarios.contains_key(title) || !program.uses_layout {
            return false;
        }
        let Some(body) = crate::language::drill_body(&program.source, title) else {
            return false;
        };
        // The old app may have a drill of this name that says something else.
        let name = json!(self.untaken(title.to_owned())).to_string();
        let drill = format!("drill {name}{body}");
        self.passes(self.to, &drill, &name) && !self.passes(self.from, &drill, &name)
    }

    fn passes(&self, app: &App, drill: &str, title: &str) -> bool {
        let source = app.program.source.trim_end();
        let source = if app.program.uses_layout {
            format!("{source}\n\n{drill}")
        } else {
            let Some(open) = source.strip_suffix('}') else {
                return false;
            };
            format!("{open}\n{drill}}}\n")
        };
        let Ok(title) = serde_json::from_str::<String>(title) else {
            return false;
        };
        crate::language::compile(&source)
            .and_then(|program| App::new(program, app.seed.clone(), app.grants.clone()))
            .is_ok_and(|app| app.scenario(&title).is_ok())
    }
}
