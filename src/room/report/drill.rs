//! A report as a drill: the few rows it takes, what somebody did and what
//! should come of it. It fails with the program that had the mistake, so it
//! stays behind in the app as the test of the fix.
use super::*;
use crate::room::hunt::literal;

/// Nobody reads a drill with more rows, or keeps it up to date.
const ROWS: usize = 40;
const LETTERS: usize = 4_000;
/// How long to look for rows to leave out.
const SEARCH: Duration = Duration::from_secs(2);
const AGENT: &str = "Agent";

/// The rows of some tables. In the others there is what the app begins with.
type Given = BTreeMap<String, Vec<Row>>;

/// A drill and its title.
struct Draft {
    title: String,
    lines: Vec<String>,
}

impl App {
    /// This app with one more drill. It isn't one that anybody runs.
    pub(in crate::room) fn with_drill(&self, drill: &str) -> Result<Self> {
        let source = self.program.source.trim_end();
        let source = if self.program.uses_layout {
            format!("{source}\n\n{drill}")
        } else {
            let open = source.strip_suffix('}').context("Expected an app")?;
            format!("{open}\n{drill}}}\n")
        };
        let program = crate::language::compile(&source)?;
        App::new(program, self.seed.clone(), self.grants.clone())
    }

    /// `drill "…":` with these steps, the way this program is written.
    pub(in crate::room) fn written(&self, title: &str, lines: &[String]) -> String {
        let title = json!(title);
        match self.program.uses_layout {
            true => format!("drill {title}:\n    {}\n", lines.join("\n    ")),
            false => format!(
                "  scenario {title} {{\n    {}\n  }}\n",
                lines.join("\n    ")
            ),
        }
    }

    /// `split(1, 2)`, as somebody would write it in a drill.
    pub(in crate::room) fn quoted(&self, action: &str, args: &Row) -> Option<String> {
        let program = &self.program;
        let params = match program.actions.get(action) {
            Some(action) => &action.params,
            None => &program.functions.get(action)?.params,
        };
        let args: Option<Vec<_>> = params
            .iter()
            .map(|(key, kind)| literal(program, kind, args.get(key)?))
            .collect();
        Some(format!("{action}({})", args?.join(", ")))
    }

    /// `given loans(id: 1, item: "Dune")`, without what goes without saying.
    fn row(&self, table: &str, row: &Row) -> Option<String> {
        let program = &self.program;
        let defaults = program.defaults.get(table);
        let mut columns = vec![];
        for (name, kind) in &program.tables[table] {
            let value = row.get(name).unwrap_or(&Value::Null);
            let usual = defaults.and_then(|defaults| defaults.get(name));
            if usual == Some(value) || usual.is_none() && kind.optional() && value.is_null() {
                continue;
            }
            columns.push(format!("{name}: {}", literal(program, kind, value)?));
        }
        Some(format!("given {table}({})", columns.join(", ")))
    }
}

impl Report {
    /// An agent is always called `Agent` in a drill.
    fn for_drills(&self) -> Self {
        let mut report = self.clone();
        let own = |name: &Option<String>, role| name.clone().filter(|_| role == Some(Role::Agent));
        let attempt = self.attempt.as_ref();
        let names = [
            own(&self.me, attempt.map(|attempt| attempt.role)),
            own(
                &attempt.and_then(|attempt| attempt.drafted_me.clone()),
                attempt.and_then(|attempt| attempt.drafted_by),
            ),
        ];
        for name in names.iter().flatten() {
            let cells = report.rows.values_mut().flatten();
            let cells = cells.flat_map(Row::values_mut);
            let typed = report.attempt.iter_mut();
            let typed = typed.flat_map(|attempt| attempt.args.values_mut());
            cells
                .chain(typed)
                .for_each(|value| rename(value, name, AGENT));
            for known in [&mut report.me]
                .into_iter()
                .chain(report.attempt.iter_mut().map(|it| &mut it.drafted_me))
            {
                if known.as_ref() == Some(name) {
                    *known = Some(AGENT.into());
                }
            }
        }
        report
    }

    /// Whether it still stops at the same statement with these rows.
    fn still_fails(&self, app: &App, rows: &State) -> bool {
        let halt = app.halt(rows, latest(rows), self.attempt.as_ref());
        halt.is_some_and(|halt| {
            let place = app.place(&halt).ok();
            let id = place.and_then(|place| identity(&self.app, &halt, &place).ok());
            halt.rule == self.rule && id.as_ref() == Some(&self.id)
        })
    }

    /// The rows to begin with, fewest first.
    fn starts(&self, app: &App, all: &State) -> Vec<Given> {
        let whole: Given = all
            .keys()
            .map(|name| {
                (
                    name.clone(),
                    self.rows.get(name).cloned().unwrap_or_default(),
                )
            })
            .collect();
        let until = Instant::now() + SEARCH;
        let same = |rows: &State| Instant::now() < until && self.still_fails(app, rows);
        let fewer = |mut rows: State, given: &mut Given| {
            for (name, own) in given.iter_mut() {
                let mut size = own.len();
                while size > 0 {
                    let mut at = 0;
                    while at < own.len() {
                        let end = own.len().min(at + size);
                        let mut less = rows.clone();
                        let table = less.get_mut(name).expect("own table");
                        for row in &own[at..end] {
                            table.remove_mut(&row["id"].as_i64().unwrap_or_default());
                        }
                        if same(&less) {
                            rows = less;
                            own.drain(at..end);
                        } else {
                            at = end;
                        }
                    }
                    size = if size == 1 { 0 } else { size.div_ceil(2) };
                }
            }
        };
        // The app's own rows tell its maker more than those of a stranger.
        let (mut rows, mut given) = (all.clone(), whole.clone());
        for (name, table) in &app.seed {
            let mut other = rows.clone();
            other.insert(name.clone(), table.clone());
            if same(&other) {
                rows = other;
                given.remove(name);
            }
        }
        fewer(rows, &mut given);
        let mut least = whole.clone();
        fewer(all.clone(), &mut least);
        let mut found = vec![given, least, whole];
        found.dedup();
        found
    }

    /// The steps up to the one that failed, and what to call them.
    fn steps(&self, app: &App, given: &Given) -> Option<Draft> {
        let mut lines = vec![];
        let now = |clock: &Clock| Some(format!("now {}", calendar::typed(&clock.now)?));
        let attempt = self.attempt.as_ref();
        let first = attempt.and_then(|attempt| attempt.drafted_at.as_ref());
        let first = first.or(self.clock.as_ref());
        if let Some(clock) = first {
            lines.push(now(clock)?);
        }
        for (table, rows) in given {
            if rows.is_empty() {
                lines.push(format!("given no {table}"));
            }
            for row in rows {
                lines.push(app.row(table, row)?);
            }
        }
        let is = |name: &str| format!("me {}", json!(name));
        let me = self.me.as_deref().map(is);
        let Some(attempt) = attempt else {
            lines.extend(me);
            let title = "The page opens".into();
            return Some(Draft { title, lines });
        };
        let call = app.quoted(&attempt.action, &attempt.args)?;
        let by = |role| match role {
            Role::Agent => "agent",
            _ => "human",
        };
        let mut title = call.clone();
        match (attempt.drafted_by, attempt.through) {
            (_, Some(_)) => {
                lines.extend(me);
                lines.push(format!("call {call}"));
            }
            (None, None) => {
                lines.extend(me.filter(|_| attempt.role != Role::Agent));
                lines.push(format!("{} {call}", by(attempt.role)));
            }
            (Some(author), None) => {
                let drafted = attempt.drafted_me.as_deref().map(is);
                lines.extend(drafted.filter(|_| author != Role::Agent));
                lines.push(format!("{} {call}", by(author)));
                if let Some(clock) = self.clock.as_ref().filter(|clock| Some(*clock) != first) {
                    lines.push(now(clock)?);
                }
                lines.extend(me);
                lines.push("approve".into());
                title = format!("approving {call}");
            }
        }
        // It is there to recognize it, and the values are in the drill anyway.
        if title.chars().count() > 80 {
            title = format!("{}(…)", title.split('(').next().unwrap_or_default());
        }
        Some(Draft { title, lines })
    }

    /// What should come of it, now that `outcome` does. Without a fix that is
    /// what they wanted.
    fn ends(&self, app: &App, draft: &mut Draft, outcome: Option<&Value>) -> Option<&'static str> {
        let Some(attempt) = &self.attempt else {
            draft
                .lines
                .push(format!("expect not {}", json!(self.error)));
            return Some("");
        };
        let approves = attempt.drafted_by.is_some();
        let result = outcome.and_then(|outcome| outcome["result"].as_str());
        Some(match result {
            Some("refused") if approves => return None,
            Some("refused") => {
                let why = &outcome?["error"];
                let last = draft.lines.last_mut()?;
                last.push_str(&format!(" expect blocked {why}"));
                " is refused"
            }
            Some("withdrawn") if attempt.through.is_some() || approves => return None,
            Some("withdrawn") => {
                draft.lines.pop();
                let call = app.quoted(&attempt.action, &attempt.args)?;
                draft.lines.push(format!("expect not {call}"));
                " is not on the page"
            }
            _ => {
                let gives = outcome.and_then(|outcome| outcome.get("gives"));
                let output = app.program.actions.get(&attempt.action);
                let output = output.and_then(|action| action.output.as_ref());
                let gives = gives.zip(output).filter(|_| attempt.through.is_some());
                let proposal = app.program.actions.get(&attempt.action)?.proposal;
                let waits = !approves && (attempt.role == Role::Agent || proposal);
                draft.lines.push(match gives {
                    Some((gives, kind)) => {
                        format!("expect gives {}", literal(&app.program, kind, gives)?)
                    }
                    None if waits => "expect pending".into(),
                    None => "expect clear".into(),
                });
                " goes through"
            }
        })
    }

    /// Text to paste into the app, or why there is none. It fails with the
    /// program it happened in. With a fix, whose outcome is `outcome`, it also
    /// passes there.
    pub fn drill(&self, fix: Option<(&Image, &Value)>) -> Result<String> {
        let old = self.program()?;
        let report = self.for_drills();
        let all = report.rows(&old)?;
        // One that doesn't work says nothing about how it should end.
        let results = ["works", "refused", "nothing", "withdrawn"];
        let fix = fix.filter(|(_, outcome)| results.iter().any(|it| outcome["result"] == **it));
        let new = fix.map(|(image, _)| image.still()).transpose()?;
        let outcome = fix.map(|(_, outcome)| outcome);
        let app = new.as_ref().unwrap_or(&old);
        let mut why = "It has something that nobody can write down in a drill, such as a revision.";
        for given in report.starts(&old, &all) {
            if given.values().map(Vec::len).sum::<usize>() > ROWS {
                why = "It takes more than 40 rows to fail like this.";
                continue;
            }
            let Some(mut draft) = report.steps(&old, &given) else {
                continue;
            };
            let Some(ends) = report.ends(app, &mut draft, outcome) else {
                continue;
            };
            let taken = |title: &str| {
                let mut both = [Some(&old), new.as_ref()].into_iter().flatten();
                both.any(|app| app.program.scenarios.contains_key(title))
            };
            let title = format!("{}{ends}", draft.title);
            let mut more = (2..).map(|n| format!("{title} ({n})"));
            let title = match taken(&title) {
                true => more.find(|title| !taken(title)).unwrap_or(title),
                false => title.clone(),
            };
            let drill = app.written(&title, &draft.lines);
            if drill.chars().count() > LETTERS {
                why = "What somebody entered is too long for one.";
                continue;
            }
            why = "It only fails like this in that session, and not from the rows that a drill begins with.";
            let failed = old
                .with_drill(&old.written(&title, &draft.lines))
                .map(|app| app.scenario(&title));
            let Ok(Err(error)) = failed else { continue };
            // Not because the drill itself has a mistake.
            let said = numberless(&format!("{error:#}"));
            let gone = outcome.is_some_and(|it| it["result"] == "withdrawn");
            let mistake = numberless(&self.message(&old)?);
            // The answer to a call is quoted.
            let quoted = json!(mistake).to_string();
            let known = said.contains(&mistake) || said.contains(quoted.trim_matches('"'));
            if self.attempt.is_some() && !gone && !known {
                continue;
            }
            if let Some(new) = &new
                && !(new.with_drill(&drill)).is_ok_and(|app| app.scenario(&title).is_ok())
            {
                continue;
            }
            return Ok(drill);
        }
        bail!(why)
    }

    /// The error as this program words it.
    fn message(&self, app: &App) -> Result<String> {
        let rows = self.rows(app)?;
        let halt = app.halt(&rows, latest(&rows), self.attempt.as_ref());
        Ok(halt.context("It doesn't fail any more.")?.message)
    }
}
