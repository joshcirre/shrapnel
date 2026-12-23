//! A fuse in a session. What it waits for is a row, and a reply goes through
//! the whole fuse again on the rows of now. Nothing it did before that counts
//! until it is done, so a wait can take days and nobody sees half of it.
use super::*;
use crate::language::RUN;

/// What a question keeps for when somebody answers it.
#[derive(Serialize, Deserialize)]
struct Saved {
    args: Row,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    answers: Vec<Answer>,
    asked: Wait,
    /// Who started it, for a program that asks who somebody is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<Arc<str>>,
}

/// The replies that a fuse has so far. Each one counts for the question that
/// it was given to, and only once.
pub(super) struct Going {
    answers: Vec<Answer>,
    used: Vec<bool>,
}

impl Going {
    fn new(answers: Vec<Answer>) -> Self {
        Self {
            used: vec![false; answers.len()],
            answers,
        }
    }

    pub(super) fn step(&self) -> usize {
        self.used.iter().filter(|used| **used).count() + 1
    }

    /// The reply to exactly this. A question that changed is a new one.
    pub(super) fn reply(&mut self, asked: &Wait) -> Option<Value> {
        let same = |old: &Wait| {
            old.effect == asked.effect
                && old.provider == asked.provider
                && old.instruction == asked.instruction
                && old.binding == asked.binding
                && old.args == asked.args
                && old.schema == asked.schema
        };
        let mut all = self.answers.iter().zip(&self.used);
        let at = all.position(|(answer, used)| !used && same(&answer.request))?;
        self.used[at] = true;
        Some(self.answers[at].value.clone())
    }
}

impl<'a> Machine<'a> {
    /// Take a question away, as its reply is there.
    fn answered(&mut self, table: &str, id: i64) -> Result<Saved> {
        if self.capture == Capture::Journal {
            self.seen.entry(table.to_owned()).or_default().point(id);
        }
        let gone = "Somebody answered this already, or it isn't asked anymore.";
        let row = self.state[table].get(&id);
        let row = row.ok_or_else(|| Halt::rule(gone))?;
        let saved = row.fields[RUN].as_str().context("Expected a run")?;
        let saved = serde_json::from_str(saved).context("This question can't go on")?;
        self.rows_mut(table).delete(id);
        Ok(saved)
    }

    pub(super) fn fuse(
        &mut self,
        name: &'a str,
        op: Option<&'a str>,
        vars: &Locals<'_, '_>,
    ) -> Result<()> {
        let fuse = &self.app.fuses[name];
        let mut args = vars.all();
        let mut answers = vec![];
        let mut by = self.state.me.clone().filter(|_| self.app.uses_me);
        if let Some(op) = op {
            let question = &fuse.questions[op];
            let id = args.remove("id").and_then(|id| id.as_i64());
            let id = id.context("Invalid row ID")?;
            let value = match question.parts {
                true => json!(args),
                false => args.remove("reply").context("Missing reply")?,
            };
            let saved = self.answered(&format!("{name}.{op}"), id)?;
            // That is all a no does, whatever the rows are like by now.
            if saved.asked.provider == "approval" && value != true {
                return Ok(());
            }
            (args, answers, by) = (saved.args, saved.answers, saved.by);
            answers.push(Answer {
                request: saved.asked,
                value,
            });
        }
        // An app can have other parameters since then.
        let known = &self.app.actions[name].params;
        let fits = self.app.validate(known, &args);
        fits.context("This was asked by an earlier version, and it can't go on in this one")?;
        let before = self.state.clone();
        let mine = self.state.me.clone();
        if self.app.uses_me && by != mine {
            self.state.to_mut().me.clone_from(&by);
        }
        self.going = Some(Going::new(answers));
        let flow = self.block(&fuse.body, &mut Locals::with_args(&args));
        let going = self.going.take().context("Expected a fuse")?;
        let unused = op.is_some() && !going.used.last().copied().unwrap_or(true);
        match flow {
            Err(error) if op.is_some() && error.is::<Failure>() => {
                self.go_back(before);
                self.effects.clear();
                self.said.clear();
                self.say(&format!("This ended without a change: {error}."));
            }
            Err(error) => return Err(error),
            Ok(Flow::Wait(asked)) => {
                self.go_back(before);
                self.effects.clear();
                self.question(name, *asked, args, going.answers, by)?;
                if unused {
                    let again = "Something changed since this was asked, so there is a new question. Your answer still counts if the same one comes up again.";
                    self.say(again);
                }
            }
            Ok(_) => {
                if self.app.uses_me && by != mine {
                    self.state.to_mut().me = mine;
                }
                if unused {
                    self.say("Something changed since this was asked, so it went on without your answer.");
                }
            }
        }
        Ok(())
    }

    /// Put down what the fuse waits for.
    fn question(
        &mut self,
        name: &str,
        asked: Wait,
        args: Row,
        answers: Vec<Answer>,
        by: Option<Arc<str>>,
    ) -> Result<()> {
        let questions = &self.app.fuses[name].questions;
        let mut found = questions.iter().filter(|(_, it)| it.signal == asked.effect);
        let (op, _) = found.next().context("Unknown question")?;
        let table = format!("{name}.{op}");
        let mut fields = Row::new();
        for (column, _) in &self.app.tables[&table] {
            let value = asked.args.get(column).or_else(|| args.get(column));
            if let Some(value) = value {
                fields.insert(column.clone(), value.clone());
            }
        }
        let saved = Saved {
            args,
            answers,
            asked,
            by,
        };
        fields.insert(RUN.into(), serde_json::to_string(&saved)?.into());
        self.put(&table, fields)?;
        Ok(())
    }
}

impl Program {
    /// What a question looks like in this version of the program, unless its
    /// fuse can't go on here. If it asks for something else now, whoever
    /// answers gets the new question first.
    #[cfg(feature = "sessions")]
    pub(crate) fn moved_question(&self, table: &str, before: &Cells) -> Option<Cells> {
        let (name, op) = table.split_once('.')?;
        let (fuse, columns) = (self.fuses.get(name)?, self.tables.get(table)?);
        fuse.questions.get(op)?;
        let mut saved: Saved = serde_json::from_str(before.get(RUN)?.as_str()?).ok()?;
        let params = &self.actions.get(name)?.params;
        for (param, _) in params.iter().filter(|(_, kind)| kind.optional()) {
            saved.args.entry(param.clone()).or_insert(Value::Null);
        }
        self.validate(params, &saved.args).ok()?;
        let mut fields = Row::new();
        for (column, kind) in columns.iter().filter(|(column, _)| column != RUN) {
            let own = (column == "id").then(|| before.get("id")).flatten();
            let asked = saved.asked.args.get(column);
            let value = own.or(asked).or_else(|| saved.args.get(column));
            let value = value.filter(|value| kind.accepts(self, value)).cloned();
            fields.insert(column.clone(), value.or_else(|| kind.empty())?);
        }
        fields.insert(RUN.into(), serde_json::to_string(&saved).ok()?.into());
        Some(fields.into())
    }
}
