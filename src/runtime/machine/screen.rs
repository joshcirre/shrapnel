use super::*;
use crate::language::{Display, Example};

/// The portable journal only stores these invocations. A recorded decision
/// must match an actual button or form at that exact checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    #[serde(serialize_with = "field_kind")]
    pub kind: Kind,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
}

// Keep the full declared type for validation. Clients only need a control
// type and the legal wire values, even for enums defined in a module.
fn field_kind<S: serde::Serializer>(kind: &Kind, out: S) -> std::result::Result<S::Ok, S::Error> {
    if matches!(kind, Kind::Named(_)) {
        out.serialize_str("Enum")
    } else {
        kind.serialize(out)
    }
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
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub facts: BTreeMap<String, Vec<Value>>,
    #[serde(skip)]
    pub(crate) revisions: BTreeMap<String, i64>,
}

impl Projection {
    fn validate_choices(&self) -> Result<()> {
        // In small screens the direct check avoids allocating an index.
        // In a long list the common case is many buttons (or identical
        // forms) with different record IDs. Hash borrowed decisions once.
        fn unique(choice: &Choice, valid: bool) -> Result<()> {
            ensure!(
                valid,
                "Two choices offer the same decision for {}. Bind different arguments.",
                choice.decision.action
            );
            Ok(())
        }
        let choices = &self.choices;
        if choices.len() <= 12 {
            for (index, choice) in choices.iter().enumerate() {
                unique(
                    choice,
                    !choices[..index].iter().any(|other| other.overlaps(choice)),
                )?;
            }
            return Ok(());
        }
        let mut exact = std::collections::HashSet::with_capacity(choices.len());
        let forms = choices.iter().any(|c| !c.fields.is_empty());
        let mut by_action: BTreeMap<&str, Vec<Vec<&Choice>>> = BTreeMap::new();
        for choice in choices {
            unique(choice, exact.insert(&choice.decision))?;
            if !forms {
                continue;
            }
            // A field is a wildcard. Only groups with different sets of
            // fixed fields can overlap without being exact duplicates.
            let groups = by_action.entry(&choice.decision.action).or_default();
            let mut matching = None;
            for (i, group) in groups.iter().enumerate() {
                if group[0]
                    .decision
                    .args
                    .keys()
                    .eq(choice.decision.args.keys())
                {
                    matching = Some(i);
                } else {
                    unique(choice, !group.iter().any(|other| other.overlaps(choice)))?;
                }
            }
            match matching {
                Some(i) => groups[i].push(choice),
                None => groups.push(vec![choice]),
            }
        }
        Ok(())
    }
}

impl<'a> Machine<'a> {
    fn text(&mut self, expr: &Expr, vars: &Locals<'_, '_>) -> Result<String> {
        match self.eval(expr, vars)? {
            Value::String(s) => Ok(s),
            _ => bail!("Expected text"),
        }
    }

    fn number(&mut self, expr: &Expr, vars: &Locals<'_, '_>) -> Result<i64> {
        self.eval(expr, vars)?
            .as_i64()
            .context("Expected an integer")
    }

    pub(super) fn render(&mut self, display: &'a Display, vars: &mut Locals<'a, '_>) -> Result<()> {
        // Replaying an intermediate checkpoint still evaluates expressions,
        // validates ranges and collects choices. Only the final projection
        // needs a JSON tree for the renderer.
        let node = match display {
            Display::Audience(channel, body) => {
                if self.channel == channel
                    || self.channel == "web"
                        && (channel == "offline" && self.offline
                            || channel == "online" && !self.offline)
                {
                    self.nested(body, vars)?;
                }
                return Ok(());
            }
            Display::Section(_, body) | Display::Group(_, _, body) => {
                let start = self.projection.elements.len();
                self.nested(body, vars)?;
                if !self.paint {
                    return Ok(());
                }
                let children = self.projection.elements.split_off(start);
                let mut node = match display {
                    Display::Section(id, _) => json!({"kind":"section","id":id}),
                    Display::Group(kind, tone, _) => json!({"kind":kind, "tone":tone}),
                    _ => unreachable!(),
                };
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
            Display::Link(label, path, tone) => {
                let text = self.text(label, vars)?;
                ensure!(!text.trim().is_empty(), "Include a link label.");
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":"link", "tone":tone, "text":text, "href":path})
            }
            Display::Image(path, alt) => {
                let text = self.text(alt, vars)?;
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":"image", "text":text, "src":path})
            }
            Display::Rule if !self.paint => return Ok(()),
            Display::Rule => json!({"kind":"rule"}),
            Display::Evidence(name, expr) => {
                if self.channel == "agent" {
                    let value = self.eval(expr, vars)?;
                    if self.paint {
                        self.projection
                            .facts
                            .entry(name.clone())
                            .or_default()
                            .push(value);
                    }
                }
                return Ok(());
            }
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
                if self
                    .projection
                    .metrics
                    .insert(text.clone(), value)
                    .is_some()
                {
                    return Err(halt::Quoting("Duplicate metric", text).into());
                }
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
                                options: if let Kind::Named(ty) = kind
                                    && let Definition::Enum(values) = &self.app.types[ty]
                                {
                                    values.iter().cloned().collect()
                                } else {
                                    Vec::new()
                                },
                                label,
                                default: defaults.remove(name),
                            })
                        })
                        .collect::<Result<_>>()?,
                };
                ensure!(!choice.label.trim().is_empty(), "Empty button for {action}");
                let index = self.projection.choices.len();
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
                let args = self.values(args, vars)?;
                self.block(
                    &self.app.components[name].body,
                    &mut Locals::with_args(&args),
                )
                .with_context(|| format!("Rendering {name}"))?;
                return Ok(());
            }
        };
        self.projection.elements.push(node);
        Ok(())
    }
}

impl Program {
    /// Typed, pure components for a public recording. No table access or
    /// action invocation is granted to presentation code by the site builder.
    #[cfg(feature = "native")]
    pub fn present(&self, name: &str, args: Row) -> Result<Projection> {
        let component = self
            .components
            .get(name)
            .with_context(|| format!("Unknown component {name}"))?;
        ensure!(
            component.needs.is_empty(),
            "Presentation component {name} must be pure"
        );
        self.validate(&component.params, &args)?;
        let state = State::new();
        let grants = Names::new();
        let mut m = Machine::new(self, Cow::Borrowed(&state), 0, &[], &grants, "web");
        m.block(&component.body, &mut Locals::with_args(&args))?;
        ensure!(
            m.projection.choices.is_empty(),
            "Presentation component {name} cannot contain actions"
        );
        Ok(m.projection)
    }

    /// The downloadable site is a web projection with offline copy and links.
    #[cfg(feature = "native")]
    pub fn offline_screen(&self, state: &State, grants: &Names) -> Result<Projection> {
        self.project_target(state, grants, "web", true, true, None)
    }
    #[cfg(feature = "sessions")]
    pub(crate) fn scenario_values(
        &self,
        expressions: &Assignments,
        state: &State,
        vars: &Row,
    ) -> Result<Row> {
        let grants = Names::new();
        Machine::new(self, Cow::Borrowed(state), 0, &[], &grants, "web")
            .values(expressions, &Locals::with_args(vars))
    }
    // Example arguments have an empty capability set. Only pure expressions
    // can produce inputs and expected numbers.
    pub(crate) fn example_inputs(
        &self,
        example: &Example,
        state: &State,
    ) -> Result<(Vec<Decision>, BTreeMap<String, i64>)> {
        let grants = Names::new();
        let mut m = Machine::new(self, Cow::Borrowed(state), 0, &[], &grants, "web");
        let vars = Locals::default();
        let choices = example
            .choices
            .iter()
            .map(|(location, action, params)| {
                Ok(Decision {
                    action: action.clone(),
                    args: m.values(params, &vars).with_context(|| location.clone())?,
                })
            })
            .collect::<Result<_>>()?;
        let targets = example
            .expected
            .iter()
            .map(|(name, (location, v))| {
                Ok((
                    name.clone(),
                    m.number(v, &vars).with_context(|| location.clone())?,
                ))
            })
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
        self.project_target(state, grants, channel, paint, false, None)
    }

    pub(crate) fn project_target(
        &self,
        state: &State,
        grants: &Names,
        channel: &str,
        paint: bool,
        offline: bool,
        trace: Option<&Trace>,
    ) -> Result<Projection> {
        let screen = self
            .screen
            .as_ref()
            .context("Add a screen to play this workspace")?;
        if let Some(need) = screen.needs.difference(grants).next() {
            bail!("Missing grant {need} for screen");
        }
        let mut m = Machine::new(self, Cow::Borrowed(state), 0, &[], grants, channel);
        m.paint = paint;
        m.offline = offline;
        m.trace = trace;
        let drawn = m.block(&screen.body, &mut Locals::default());
        drawn
            .with_context(|| format!("Rendering {}", screen.title))
            .and_then(|_| m.projection.validate_choices())
            .map_err(|error| {
                let mut halt = Halt::from(error);
                // A page can look at all of what it may read.
                let tables = screen.needs.iter();
                halt.reads = tables
                    .filter_map(|need| Some((need.strip_suffix(".read")?.to_owned(), None)))
                    .collect();
                halt
            })?;
        Ok(m.projection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A faster index cannot weaken the invariant that any complete submission
    // maps back to exactly one label. Compare with the pairwise definition on
    // both sides of the threshold, across buttons and partial forms.
    #[test]
    fn indexed_choices_agree_with_pairwise_overlap_checks() {
        let mut checked = 0;
        for size in [2, 12, 13, 27, 100] {
            for variation in 0..41 {
                let mut projection = Projection::default();
                for i in 0..size {
                    let mut args = Row::new();
                    let mut fields = vec![];
                    for (number, name) in ["id", "value", "count"].into_iter().enumerate() {
                        let fixed = variation % 5 == 0 || (i + variation + number) % 3 != 0;
                        if fixed {
                            let v = if i == size - 1 && variation % 4 == 0 {
                                0
                            } else {
                                i
                            };
                            args.insert(name.into(), json!(v));
                        } else {
                            fields.push(Field {
                                name: name.into(),
                                label: name.into(),
                                kind: Kind::Int,
                                options: Vec::new(),
                                default: None,
                            });
                        }
                    }
                    projection.choices.push(Choice {
                        label: format!("Test {i}"),
                        detail: None,
                        fields,
                        decision: Decision {
                            action: format!("act{}", i % (variation % 3 + 1)),
                            args,
                        },
                    });
                }
                let expected = projection.choices.iter().enumerate().all(|(i, choice)| {
                    !projection.choices[..i]
                        .iter()
                        .any(|earlier| earlier.overlaps(choice))
                });
                assert_eq!(
                    projection.validate_choices().is_ok(),
                    expected,
                    "size {size}, variation {variation}"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 205);
    }
}
