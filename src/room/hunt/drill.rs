//! Turn a case into a drill, and prove that it tells the two versions apart.
use super::*;
use crate::language::Definition;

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
            Definition::Struct(_) => None,
        },
        Kind::Date | Kind::Time => value.as_str().map(str::to_owned),
        // A drill can't name a second, except the first of a minute.
        Kind::DateTime => value.as_str()?.strip_suffix(":00").map(str::to_owned),
        Kind::Optional(_) if value.is_null() => Some("none".into()),
        Kind::Optional(kind) => literal(program, kind, value),
        Kind::Revision | Kind::Vector(_) | Kind::Row(_) | Kind::Nothing => None,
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
        let (_, _, _, new) = self.walk(&case.path, case.class)?;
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
                None => format!("now {}", now.strip_suffix(":00")?),
            });
        }
        let mut title = String::new();
        let mut earlier: Vec<String> = vec![];
        let mut draft = None;
        for (index, act) in case.path.iter().enumerate() {
            let last = index + 1 == case.path.len();
            if !title.is_empty() && !earlier.contains(&title) {
                earlier.push(title.clone());
            }
            match act {
                Move::Look { .. } => return None,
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
                Move::Choose {
                    agent, decision, ..
                } => {
                    let role = if *agent { "agent" } else { "human" };
                    let actor = if *agent { Role::Agent } else { Role::Reviewer };
                    let (_, decision) = self.to.fit(&self.to.look(&here.new, actor), decision)?;
                    let action = program.actions.get(&decision.action)?;
                    title = call(&decision.action, &action.params, &decision.args)?;
                    if *agent || action.proposal {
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
            Turn::Absent | Turn::Seen(_) | Turn::Refused { fault: Some(_), .. } => return None,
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
                let before = self.to.look(&here.new, Role::Reviewer).metrics.clone();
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
                if checks == 0 && !waits {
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
