use super::*;
use crate::language::{Display, Example};

/// The portable journal only stores these invocations. A recorded decision
/// must match an actual button or form at that exact checkpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub action: String,
    #[serde(default, skip_serializing_if = "Row::is_empty")]
    pub args: Row,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Choice {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub decision: Decision,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
}

impl Choice {
    pub(crate) fn matches(&self, decision: &Decision) -> bool {
        self.decision.action == decision.action
            && self
                .decision
                .args
                .iter()
                .all(|(key, value)| decision.args.get(key) == Some(value))
            && decision.args.keys().all(|key| {
                self.decision.args.contains_key(key) || self.fields.iter().any(|f| &f.name == key)
            })
    }

    // Every possible submission needs one unambiguous label on replay. Two
    // forms for the same action must disagree on a fixed argument.
    fn overlaps(&self, other: &Self) -> bool {
        self.decision.action == other.decision.action
            && self
                .decision
                .args
                .iter()
                .all(|(key, value)| other.decision.args.get(key).is_none_or(|v| v == value))
    }
}

#[derive(Default, Debug, Serialize, PartialEq)]
pub struct Projection {
    pub elements: Vec<Value>,
    pub choices: Vec<Choice>,
    pub metrics: BTreeMap<String, i64>,
    #[serde(skip)]
    pub(crate) revisions: BTreeMap<String, i64>,
}

impl Machine<'_> {
    fn text(&mut self, expr: &Expr, vars: &Row) -> Result<String> {
        match self.eval(expr, vars)? {
            Value::String(s) => Ok(s),
            _ => bail!("Expected text"),
        }
    }

    fn number(&mut self, expr: &Expr, vars: &Row) -> Result<i64> {
        self.eval(expr, vars)?
            .as_i64()
            .context("Expected an integer")
    }

    pub(super) fn render(&mut self, display: &Display, vars: &mut Row) -> Result<()> {
        // Replaying an intermediate checkpoint still evaluates expressions,
        // validates ranges and collects choices. Only the final projection
        // needs a JSON tree for the renderer.
        let node = match display {
            Display::Audience(channel, body) => {
                if self.channel == channel {
                    self.nested(body, vars)?;
                }
                return Ok(());
            }
            Display::Group(kind, tone, body) => {
                let start = self.projection.elements.len();
                self.nested(body, vars)?;
                if !self.paint {
                    return Ok(());
                }
                let children = self.projection.elements.split_off(start);
                let mut node = json!({"kind":kind, "tone":tone});
                node["children"] = Value::Array(children);
                node
            }
            Display::Copy(kind, expr, tone) => {
                let text = self.text(expr, vars)?;
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":kind, "tone":tone, "text":text})
            }
            Display::Rule if !self.paint => return Ok(()),
            Display::Rule => json!({"kind":"rule"}),
            Display::Fact(label, value, tone) => {
                let text = self.text(label, vars)?;
                let value = self.text(value, vars)?;
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":"fact", "tone":tone, "text":text, "value":value})
            }
            Display::Metric(label, value, origin, tone) => {
                let text = self.text(label, vars)?;
                let value = self.number(value, vars)?;
                ensure!(
                    self.projection
                        .metrics
                        .insert(text.clone(), value)
                        .is_none(),
                    "Duplicate metric {text}"
                );
                if let Some(origin) = origin {
                    let revision = self.number(origin, vars)?;
                    self.projection.revisions.insert(text.clone(), revision);
                }
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":"metric", "tone":tone, "text":text, "value":value})
            }
            Display::Bar {
                name,
                from,
                to,
                of,
                unit,
                tone,
            } => {
                let from = self.number(from, vars)?;
                let to = self.number(to, vars)?;
                let of = self.number(of, vars)?;
                ensure!(
                    of > 0 && 0 <= from && from <= to && to <= of,
                    "A bar must satisfy 0 <= from <= to <= of, with of > 0"
                );
                let unit = unit
                    .as_ref()
                    .map(|u| self.text(u, vars))
                    .transpose()?
                    .unwrap_or_default();
                let text = self.text(name, vars)?;
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":"bar","text":text, "tone":tone, "from":from,"to":to,"of":of,"unit":unit})
            }
            Display::Button {
                label,
                detail,
                action,
                args,
                fields,
                defaults,
            } => {
                let def = &self.app.actions[action];
                if !def.channels.contains(self.channel) || !def.needs.is_subset(self.grants) {
                    return Ok(());
                }
                let decision = Decision {
                    action: action.clone(),
                    args: self.values(args, vars)?,
                };
                let mut defaults = self.values(defaults, vars)?;
                let choice = Choice {
                    label: self.text(label, vars)?,
                    detail: detail.as_ref().map(|d| self.text(d, vars)).transpose()?,
                    decision,
                    fields: fields
                        .iter()
                        .map(|(name, kind, label)| {
                            let label = self.text(label, vars)?;
                            ensure!(!label.trim().is_empty(), "Empty label for {name}");
                            Ok(Field {
                                name: name.clone(),
                                kind: kind.clone(),
                                label,
                                default: defaults.remove(name),
                            })
                        })
                        .collect::<Result<_>>()?,
                };
                ensure!(!choice.label.trim().is_empty(), "Empty button for {action}");
                let index = self.projection.choices.len();
                ensure!(
                    !self.projection.choices.iter().any(|c| c.overlaps(&choice)),
                    "Two choices offer the same decision for {action}. Bind different arguments."
                );
                let kind = if choice.fields.is_empty() {
                    "button"
                } else {
                    "form"
                };
                self.projection.choices.push(choice);
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":kind, "index":index})
            }
            Display::Use(name, args) => {
                let mut args = self.values(args, vars)?;
                self.block(&self.app.components[name].body, &mut args)
                    .with_context(|| format!("Rendering {name}"))?;
                return Ok(());
            }
        };
        self.projection.elements.push(node);
        Ok(())
    }
}

impl Program {
    #[cfg(feature = "sessions")]
    pub(crate) fn literal_values(&self, expressions: &Assignments, state: &State) -> Result<Row> {
        let grants = Names::new();
        Machine::new(self, state, 0, &[], &grants, "web").values(expressions, &Row::new())
    }
    // Example arguments have an empty capability set. Only pure expressions
    // can produce inputs and expected numbers.
    pub(crate) fn example_inputs(
        &self,
        example: &Example,
        state: &State,
    ) -> Result<(Vec<Decision>, BTreeMap<String, i64>)> {
        let grants = Names::new();
        let mut m = Machine::new(self, state, 0, &[], &grants, "web");
        let vars = Row::new();
        let choices = example
            .choices
            .iter()
            .map(|(action, params)| {
                Ok(Decision {
                    action: action.clone(),
                    args: m.values(params, &vars)?,
                })
            })
            .collect::<Result<_>>()?;
        let targets = example
            .expected
            .iter()
            .map(|(name, v)| Ok((name.clone(), m.number(v, &vars)?)))
            .collect::<Result<_>>()?;
        Ok((choices, targets))
    }

    /// Only the visible tree and bound decisions cross the player boundary.
    pub fn project(&self, state: &State, grants: &Names, channel: &str) -> Result<Projection> {
        self.project_frame(state, grants, channel, true)
    }

    pub(crate) fn project_frame(
        &self,
        state: &State,
        grants: &Names,
        channel: &str,
        paint: bool,
    ) -> Result<Projection> {
        let screen = self
            .screen
            .as_ref()
            .context("Add a screen to play this workspace")?;
        if let Some(need) = screen.needs.difference(grants).next() {
            bail!("Missing grant {need} for screen");
        }
        let mut m = Machine::new(self, state, 0, &[], grants, channel);
        m.paint = paint;
        m.block(&screen.body, &mut Row::new())
            .with_context(|| format!("Rendering {}", screen.title))?;
        Ok(m.projection)
    }
}
