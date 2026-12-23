//! Who else uses an app that asks for `me()`, as far as its code and its rows
//! say. Their page can have what the page of whoever changed something hasn't.
use super::*;
use crate::language::{Definition, Kind};

/// How many rows to look at in each table. A host has keys for 128 people.
const ROWS: usize = 200;
/// Whose page has to stay open besides that of whoever did something.
const OTHERS: usize = 2;

/// What an attempt says that was turned away because of them.
pub(super) const ELSEWHERE: &str = "The page of somebody else fails after that";

/// Where a program has the names of people.
#[derive(Default)]
pub(super) struct Signed {
    /// Columns that are compared with `me()` or get it, such as `people.name`,
    /// or only `owner` where the code doesn't say of which table.
    columns: Names,
    /// Somebody in the code, as in `me() == "Ana"`.
    names: Names,
    /// What else it calls `me()`, as in `let who = me()`.
    lets: Names,
}

impl Signed {
    pub fn of(program: &Program) -> Result<Self> {
        let mut signed = Self::default();
        if program.uses_me {
            signed.read(&serde_json::to_value(program)?, program, "");
        }
        Ok(signed)
    }

    pub fn has(&self, table: &str, column: &str) -> bool {
        self.columns.contains(column) || self.columns.contains(&format!("{table}.{column}"))
    }

    fn asks(&self, code: &Value) -> bool {
        let named = code["Ref"].as_str();
        code["Call"][0] == "me" || named.is_some_and(|name| self.lets.contains(name))
    }

    /// `inside` is the table that this part of the code is about, with a dot.
    fn read(&mut self, code: &Value, program: &Program, inside: &str) {
        match code {
            Value::Array(items) => {
                match &items[..] {
                    [Value::String(column), value] if self.asks(value) => {
                        self.columns.insert(format!("{inside}{column}"));
                    }
                    [a, Value::Bool(_), b] if self.asks(a) != self.asks(b) => {
                        let other = if self.asks(a) { b } else { a };
                        let path = other["Ref"].as_str();
                        let column = path.and_then(|it| Some(it.rsplit_once('.')?.1.to_owned()));
                        self.columns.extend(column);
                        // A text without anything between braces.
                        if let Some([text]) = other["Template"].as_array().map(Vec::as_slice) {
                            self.names.extend(text["Value"].as_str().map(str::to_owned));
                        }
                    }
                    _ => {}
                }
                let table = items.first().and_then(Value::as_str);
                let table = table.filter(|it| program.tables.contains_key(*it));
                let table = table.map(|it| format!("{it}."));
                let inside = table.as_deref().unwrap_or(inside);
                items.iter().for_each(|it| self.read(it, program, inside));
            }
            Value::Object(map) => {
                if let Some(column) = map.get("column").and_then(Value::as_str)
                    && map.get("value").is_some_and(|value| self.asks(value))
                {
                    self.columns.insert(format!("{inside}{column}"));
                }
                if let Some(name) = map.get("Bind").and_then(|bind| bind[0].as_str())
                    && self.asks(&map["Bind"][1])
                {
                    self.lets.insert(name.to_owned());
                }
                map.values()
                    .for_each(|item| self.read(item, program, inside));
            }
            _ => {}
        }
    }
}

impl App {
    /// People that the code or these rows name. Those whose page is the most
    /// likely to have something of its own come first: who is in the code, then
    /// one for each mark in a list of people, such as `boss: true`.
    pub(super) fn known(&self, rows: &State) -> Vec<String> {
        if !self.program.uses_me {
            return vec![];
        }
        let names = self.signed.names.iter();
        let mut found: Vec<(u8, &str)> = names.map(|name| (0, name.as_str())).collect();
        for (table, rows) in rows.iter() {
            let Some(fields) = self.program.tables.get(table) else {
                continue;
            };
            let of = |fits: &dyn Fn(&Kind) -> bool| -> Vec<&String> {
                let fields = fields.iter().filter(|(_, kind)| fits(kind));
                fields.map(|(name, _)| name).collect()
            };
            let marks = of(&|kind| match kind {
                Kind::Bool => true,
                Kind::Named(name) => {
                    matches!(self.program.types.get(name), Some(Definition::Enum(_)))
                }
                _ => false,
            });
            let rows: Vec<_> = rows.values().take(ROWS).map(|row| &row.fields).collect();
            for column in of(&|kind| *kind.inner() == Kind::Text) {
                if !self.signed.has(table, column) {
                    continue;
                }
                let names = rows.iter().map(|row| row[column].as_str());
                let names: Vec<_> = names.map(Option::unwrap_or_default).collect();
                // Where somebody is in there twice, it is a list of something
                // else.
                let people = names.iter().collect::<BTreeSet<_>>().len() == names.len();
                let mut kinds = BTreeSet::new();
                for (name, row) in names.into_iter().zip(&rows) {
                    let marks: Vec<_> = marks.iter().map(|mark| &row[*mark]).collect();
                    let special = marks.iter().any(|mark| **mark == true);
                    let first = kinds.insert(json!(marks).to_string());
                    let rank = match (people, first, special) {
                        (true, true, true) => 1,
                        (true, true, false) => 2,
                        (true, false, _) => 3,
                        (false, ..) => 4,
                    };
                    found.push((rank, name));
                }
            }
        }
        found.sort_by_key(|(rank, _)| *rank);
        let mut names: Vec<String> = vec![];
        let mut taken = BTreeSet::new();
        for (_, name) in found {
            if is_person(name) && taken.insert(name.to_lowercase()) {
                names.push(name.to_owned());
            }
        }
        names
    }

    /// The same rows for some of those who aren't there right now.
    pub(super) fn others(&self, rows: &State) -> Vec<State> {
        let known = self.known(rows).into_iter();
        let others = known.filter(|name| rows.me.as_deref() != Some(name));
        let others = others.take(OTHERS).map(|name| rows.by(self.who(&name)));
        others.collect()
    }

    /// Whether a decision leaves the page of the others as open as it was. One
    /// that didn't open before is no reason to stop.
    pub(super) fn spares(&self, before: &State, after: &State) -> Result<()> {
        for rows in self.others(after) {
            if let Err(error) = self.try_page(&rows, Role::Reviewer)
                && self
                    .try_page(&before.by(rows.me.clone()), Role::Reviewer)
                    .is_ok()
            {
                return Err(error.context(ELSEWHERE));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLUB: &str = r#"app Club

enum Role { Member, Clerk }

table members { id: Int, name: Text, role: Role = Role.Member, board: Bool = false }
table notes { id: Int, by: Text, text: Text, seen: Bool = false }
table places { id: Int, name: Text }

pub(web) spark note(text: Text):
    needs notes.write
    let who = me()
    notes.insert(by: who, text: text)

page "Club":
    needs members.read, notes.read
    if members.count(name: me()) > 0 or me() == "Ana":
        text "{notes.count()}"
"#;

    #[test]
    fn those_with_a_page_of_their_own_come_first() {
        let program = crate::language::compile(CLUB).unwrap();
        let rows = json!({
            "members": [
                {"id":1,"name":"Bo"}, {"id":2,"name":"Cas"}, {"id":3,"name":"Dee","role":"Clerk"},
                {"id":4,"name":"Eli","board":true}, {"id":5,"name":"BO "}],
            "notes": [
                {"id":1,"by":"Fay","text":"Hi"}, {"id":2,"by":"Fay","text":"Again"},
                {"id":3,"by":"eli","text":"Yes","seen":true}],
            "places": [{"id":1,"name":"The hall"}],
        });
        let seed = program.seed(&rows.to_string()).unwrap();
        let grants = program.grants();
        let app = App::new(program, seed, grants).unwrap();
        // A place has a name too, but nobody asks whether that is somebody.
        assert_eq!(
            app.known(&app.seed),
            ["Ana", "Eli", "Bo", "Dee", "Cas", "Fay"]
        );
        let here = app.seed.by(app.who("Eli"));
        let others = app.others(&here);
        let others: Vec<_> = others.iter().map(|it| it.me.as_deref()).collect();
        assert_eq!(others, [Some("Ana"), Some("Bo")]);
    }
}
