//! The rows of an app at one moment. Copies share every row and every path
//! that didn't change.
use super::{Record, Result, Value, sorted::Sorted};
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{Error, MapAccess, Visitor},
    ser::SerializeMap,
};
use std::{
    collections::BTreeMap,
    fmt,
    hash::{DefaultHasher, Hash, Hasher},
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex, PoisonError},
};

type Rows = Sorted<i64, Record>;

/// The rows of a table by the hash of what they have in one column, or in a few.
pub(super) type Places = Sorted<(u64, i64), ()>;

#[derive(Clone, Debug)]
struct Column {
    /// Such as `category`, or `category,month` for both together.
    name: String,
    /// How often somebody looked for rows by what they have in it.
    asked: usize,
    places: Option<Places>,
}

/// Two values can have one hash, so every row it leads to is still checked.
pub(super) fn hash(value: &Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// One hash for a few values together, and for one value its own.
pub(super) fn among(mut hashes: impl Iterator<Item = u64>) -> u64 {
    let first = hashes.next().unwrap_or(0);
    hashes.fold(first, |all, next| {
        let mut hasher = DefaultHasher::new();
        (all, next).hash(&mut hasher);
        hasher.finish()
    })
}

impl Column {
    /// Where a row belongs. An update can leave a column out of it, and then it
    /// has no place until the update is done.
    fn hash(&self, row: &Record) -> Option<u64> {
        let mut whole = true;
        let cells = self.name.split(',').map_while(|name| {
            let cell = row.fields.get(name);
            whole &= cell.is_some();
            cell.map(hash)
        });
        let hash = among(cells);
        whole.then_some(hash)
    }
}

/// The key of [`Table::last`] next to the rows, whose keys are numbers. In a
/// list of rows it has an entry of its own.
pub(crate) const LAST: &str = "last";

/// Rows in the order of their IDs. Its JSON is a plain map of them until
/// somebody deletes the last one.
#[derive(Debug, Clone, Default)]
pub struct Table {
    rows: Rows,
    /// The highest ID that a row ever had, once that row is gone. The next
    /// row gets a higher one, so nothing that still points at the old row can
    /// find another one in its place.
    last: Option<i64>,
    /// How to find rows. Each page looks for the same ones again, and copies
    /// have this together until a row changes.
    columns: Arc<Mutex<Vec<Column>>>,
}

impl Table {
    pub fn new_sync() -> Self {
        Self::default()
    }

    pub fn insert_mut(&mut self, id: i64, mut record: Record) {
        // The first row is there for as long as most of the others.
        if let Some((_, first)) = self.rows.first() {
            record.share(first);
        }
        if self.last.is_some_and(|last| last <= id) {
            self.last = None;
        }
        self.file(id, false, |_| true);
        self.rows.insert_mut(id, record);
        self.file(id, true, |_| true);
    }

    /// Change a row, where `touched` are the columns that can become something
    /// else. To look at a long text in another one takes far too long.
    pub(super) fn change(
        &mut self,
        id: i64,
        touched: impl Fn(&str) -> bool,
        edit: impl FnOnce(&mut Record) -> Result<()>,
    ) -> Result<()> {
        self.file(id, false, &touched);
        let done = self.rows.get_mut(&id).map_or(Ok(()), edit);
        self.file(id, true, &touched);
        done
    }

    /// Add one row to what is known about the columns, or take it out.
    fn file(&mut self, id: i64, there: bool, touched: impl Fn(&str) -> bool) {
        let row = self.rows.get(&id);
        for column in own(&mut self.columns) {
            if column.places.is_none() || !column.name.split(',').any(&touched) {
                continue;
            }
            let place = row.and_then(|row| Some((column.hash(row)?, id)));
            if let (Some(places), Some(place)) = (&mut column.places, place) {
                if there {
                    places.insert_mut(place, ());
                } else {
                    places.remove_mut(&place);
                }
            }
        }
    }

    /// Where the rows are by what they have in this column. If that isn't
    /// known yet, it takes as long as a few looks at all of them.
    pub(super) fn places(&self, name: &str, needed: bool) -> Option<Places> {
        let mut columns = self.columns.lock().unwrap_or_else(PoisonError::into_inner);
        let at = columns.iter().position(|column| column.name == name);
        let at = at.unwrap_or_else(|| {
            columns.push(Column {
                name: name.to_owned(),
                asked: 0,
                places: None,
            });
            columns.len() - 1
        });
        let column = &mut columns[at];
        column.asked += 1;
        if column.places.is_none() && (needed || column.asked > ASKED) {
            let places = self.rows.iter().map(|(id, row)| {
                let hash = column.hash(row).expect("a row with every column");
                ((hash, *id), ())
            });
            let mut places: Vec<_> = places.collect();
            places.sort_unstable();
            column.places = Some(Sorted::of(places));
        }
        column.places.clone()
    }

    /// Put in a row, or leave it out, where it is not for good.
    #[cfg(feature = "native")]
    pub(crate) fn put(&mut self, id: i64, row: Option<Record>) {
        match row {
            Some(row) => self.insert_mut(id, row),
            None => {
                self.file(id, false, |_| true);
                self.rows.remove_mut(&id);
            }
        }
    }

    /// Take a row out for good. `remove_mut` only leaves it out of a copy.
    pub fn delete(&mut self, id: i64) -> bool {
        let highest = self.highest();
        self.file(id, false, |_| true);
        let found = self.rows.remove_mut(&id);
        if found && highest == id {
            self.last = Some(id);
        }
        found
    }

    fn highest(&self) -> i64 {
        let row = self.rows.last().map_or(0, |(id, _)| *id);
        self.last.unwrap_or(0).max(row).max(0)
    }

    /// An ID that no row of this table had before.
    pub fn next(&self) -> i64 {
        self.highest().saturating_add(1)
    }

    pub fn last(&self) -> Option<i64> {
        self.last
    }

    /// Go on counting from here. Only for a table that is put together again.
    pub fn resume(&mut self, last: Option<i64>) {
        let row = self.rows.last().map_or(0, |(id, _)| *id);
        self.last = last.filter(|last| *last > row);
    }
}

#[cfg(test)]
impl Table {
    /// Whether all that is known about the columns is so.
    pub(super) fn well_filed(&self) -> bool {
        let columns = self.columns.lock().unwrap();
        columns.iter().all(|column| {
            let rows = self.rows.iter();
            let right = rows.map(|(id, row)| (column.hash(row).unwrap(), *id));
            let right: std::collections::BTreeSet<_> = right.collect();
            let places = column.places.as_ref();
            places.is_none_or(|places| places.keys().eq(&right))
        })
    }
}

/// With that many looks at all rows, it pays to find out where they are.
const ASKED: usize = 3;

/// What only this copy has from now on.
fn own(columns: &mut Arc<Mutex<Vec<Column>>>) -> &mut Vec<Column> {
    if Arc::get_mut(columns).is_none() {
        let known = columns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        *columns = Arc::new(Mutex::new(known));
    }
    let own = Arc::get_mut(columns).expect("its only owner");
    own.get_mut().unwrap_or_else(PoisonError::into_inner)
}

impl Deref for Table {
    type Target = Rows;
    fn deref(&self) -> &Rows {
        &self.rows
    }
}

/// Anything can happen to the rows then, so nothing is known about them.
impl DerefMut for Table {
    fn deref_mut(&mut self) -> &mut Rows {
        self.columns = Arc::default();
        &mut self.rows
    }
}

impl<'a> IntoIterator for &'a Table {
    type Item = (&'a i64, &'a Record);
    type IntoIter = <&'a Rows as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        (&self.rows).into_iter()
    }
}

impl Serialize for Table {
    fn serialize<S: Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        let extra = usize::from(self.last.is_some());
        let mut map = out.serialize_map(Some(self.rows.size() + extra))?;
        for (id, record) in &self.rows {
            map.serialize_entry(id, record)?;
        }
        if let Some(last) = self.last {
            map.serialize_entry(LAST, &last)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Table {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Table;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("rows by ID")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Table, A::Error> {
                let mut table = Table::default();
                let mut last = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key == LAST {
                        last = Some(map.next_value()?);
                        continue;
                    }
                    let id = key
                        .parse()
                        .map_err(|_| A::Error::custom("A row ID is a number"))?;
                    table.insert_mut(id, map.next_value()?);
                }
                if let Some(last) = last {
                    table.resume(Some(last));
                    if table.last.is_none() {
                        return Err(A::Error::custom("That ID still has a row after it"));
                    }
                }
                Ok(table)
            }
        }
        from.deserialize_map(Read)
    }
}

/// What the program can know about the moment it runs in. The host writes it
/// down with every decision, because a replay has to see the same one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clock {
    /// What the clock on the wall said where the person is.
    #[serde(deserialize_with = "moment")]
    pub now: String,
    /// Where `random` begins.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub seed: u64,
}

impl Clock {
    /// The moment of every drill that doesn't name another one, and of every
    /// check that has to give the same answer tomorrow.
    pub fn fixed() -> Self {
        Self {
            now: "2026-01-01T09:00:00".into(),
            seed: 0,
        }
    }

    #[cfg(feature = "sessions")]
    pub(crate) fn day(&self) -> &str {
        self.now.get(..10).unwrap_or(&self.now)
    }

    /// What a page goes by. It is good until the next minute begins, and so is
    /// a button on it that passes the time along.
    pub fn minute(&self) -> Self {
        let minute = self.now.rsplit_once(':').map(|(minute, _)| minute);
        Self {
            now: minute.map_or_else(|| self.now.clone(), |minute| format!("{minute}:00")),
            seed: self.seed,
        }
    }

    /// Seconds until a page that showed the date, or the time, is out of date.
    pub fn lasts(&self, minute: bool) -> Option<i64> {
        let now = super::calendar::read_moment(&self.now)?;
        let unit = if minute { 60 } else { super::calendar::DAY };
        Some(unit - now.rem_euclid(unit))
    }
}

/// A recording or a saved run can come from anywhere.
fn moment<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    let now = String::deserialize(from)?;
    match super::calendar::read_moment(&now) {
        Some(_) => Ok(now),
        None => Err(D::Error::custom(
            "Write a moment with its seconds, as in 2026-12-24T09:00:00",
        )),
    }
}

fn is_zero(seed: &u64) -> bool {
    *seed == 0
}

/// All tables, and the moment they are looked at. Only the tables are part of
/// its JSON. Whoever stores a decision stores its clock with it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct State {
    tables: BTreeMap<String, Table>,
    #[serde(skip)]
    pub clock: Option<Clock>,
    /// Who acts or looks, for a program that asks. A decision has the name of
    /// its actor already, so nobody stores it with the rows.
    #[serde(skip)]
    pub me: Option<Arc<str>>,
    /// Somebody looks at it or decides on it now, and that may take only so
    /// much memory. What was saved has to come out the same again.
    #[serde(skip)]
    pub limited: bool,
    /// The rows that the last decision put in, in the order of their tables and
    /// IDs. Whoever made it gets a page that says which of its parts are about
    /// them.
    #[serde(skip)]
    pub added: Vec<(String, i64)>,
}

impl State {
    pub fn new() -> Self {
        Self::default()
    }

    /// The same rows at another moment.
    pub fn at(&self, clock: Option<Clock>) -> Self {
        Self {
            tables: self.tables.clone(),
            clock,
            me: self.me.clone(),
            limited: self.limited,
            added: self.added.clone(),
        }
    }

    /// The same rows for somebody else.
    pub fn by(&self, me: Option<Arc<str>>) -> Self {
        Self {
            me,
            ..self.at(self.clock.clone())
        }
    }

    /// Only the rows, to keep them for later. What is known about the columns
    /// takes more memory than a row that changed, and is quickly known again.
    #[cfg(feature = "native")]
    pub(crate) fn rest(&mut self) {
        for table in self.tables.values_mut() {
            table.columns = Arc::default();
        }
    }

    /// Whether both have the same rows, also if somebody made them twice.
    #[cfg(feature = "sessions")]
    pub(crate) fn same_rows(&self, other: &Self) -> bool {
        let mut tables = self.tables.iter().zip(&other.tables);
        self.tables.len() == other.tables.len()
            && tables.all(|((name, rows), (known, others))| {
                name == known
                    && rows.last == others.last
                    && rows.same(others, |row, other| {
                        row.version == other.version
                            && (Arc::ptr_eq(&row.fields, &other.fields)
                                || row.fields == other.fields)
                    })
            })
    }

    /// The rows that weren't there `before`. If some are gone, whoever did that
    /// moved one to another table or put one in its place, and then none of them
    /// is new to anybody.
    #[cfg(feature = "sessions")]
    pub(crate) fn added_since(&self, before: &Self) -> Vec<(String, i64)> {
        let mut added = vec![];
        for (name, rows) in &self.tables {
            let Some(old) = before.tables.get(name) else {
                continue;
            };
            if rows.same(old, |_, _| true) {
                continue;
            }
            if rows.size() <= old.size() {
                return vec![];
            }
            let new = rows.keys().filter(|id| !old.contains_key(id));
            let new: Vec<_> = new.map(|id| (name.clone(), *id)).collect();
            if rows.size() != old.size() + new.len() {
                return vec![];
            }
            added.extend(new);
        }
        added
    }

    /// These rows again, after all that happened `since`. An ID that was given
    /// out in the meantime stays used.
    #[cfg(feature = "sessions")]
    pub(crate) fn again(&self, since: &Self) -> Self {
        let mut rows = self.at(since.clock.clone());
        rows.me.clone_from(&since.me);
        rows.limited = since.limited;
        for (name, table) in &mut rows.tables {
            if let Some(later) = since.tables.get(name) {
                table.resume(Some(later.highest()));
            }
        }
        rows
    }
}

/// For a place that has to keep the moment too. It is a plain map of tables
/// until there is one, and then a list of both.
#[cfg(feature = "sessions")]
pub(crate) mod dated {
    use super::*;
    use serde::de::{SeqAccess, value::MapAccessDeserializer};

    pub fn serialize<S: Serializer>(state: &State, out: S) -> Result<S::Ok, S::Error> {
        match &state.clock {
            Some(clock) => (state, clock).serialize(out),
            None => state.serialize(out),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<State, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = State;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("tables by name")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<State, A::Error> {
                State::deserialize(MapAccessDeserializer::new(map))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut both: A) -> Result<State, A::Error> {
                let missing = || A::Error::custom("Expected tables and a clock");
                let mut state: State = both.next_element()?.ok_or_else(missing)?;
                state.clock = Some(both.next_element()?.ok_or_else(missing)?);
                Ok(state)
            }
        }
        from.deserialize_any(Read)
    }
}

impl Deref for State {
    type Target = BTreeMap<String, Table>;
    fn deref(&self) -> &Self::Target {
        &self.tables
    }
}

impl DerefMut for State {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.tables
    }
}

impl<'a> IntoIterator for &'a State {
    type Item = (&'a String, &'a Table);
    type IntoIter = std::collections::btree_map::Iter<'a, String, Table>;
    fn into_iter(self) -> Self::IntoIter {
        self.tables.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::{super::Row, *};

    fn record(n: i64) -> Record {
        Record {
            version: n,
            fields: std::sync::Arc::new(Row::from([("id".into(), n.into())]).into()),
        }
    }

    #[test]
    fn an_id_is_never_used_twice() {
        let mut table = Table::new_sync();
        assert_eq!(table.next(), 1);
        for id in 1..=3 {
            table.insert_mut(id, record(id));
        }
        assert!(table.delete(2));
        assert_eq!((table.last(), table.next()), (None, 4));
        assert!(table.delete(3));
        assert_eq!((table.last(), table.next()), (Some(3), 4));
        assert!(!table.delete(3));
        assert!(table.delete(1));
        assert_eq!((table.size(), table.next()), (0, 4));
        table.insert_mut(2, record(2));
        assert_eq!(table.next(), 4);
        table.insert_mut(4, record(4));
        assert_eq!((table.last(), table.next()), (None, 5));
        let mut copy = table.clone();
        copy.remove_mut(&4);
        assert_eq!((copy.last(), copy.next()), (None, 3));
    }

    #[test]
    fn a_moment_is_kept_only_where_somebody_asked_for_one() {
        #[derive(Serialize, Deserialize)]
        struct Step {
            #[serde(with = "dated")]
            state: State,
        }
        let mut table = Table::new_sync();
        table.insert_mut(1, record(1));
        let mut state = State::new();
        state.insert("notes".into(), table);
        let plain = serde_json::to_string(&state).unwrap();
        let read = |step: Step| -> Step {
            serde_json::from_str(&serde_json::to_string(&step).unwrap()).unwrap()
        };
        let step = Step { state };
        let text = serde_json::to_string(&step).unwrap();
        assert_eq!(text, format!(r#"{{"state":{plain}}}"#));
        let step = read(step);
        assert_eq!((step.state["notes"].size(), step.state.clock), (1, None));
        let dated = read(Step {
            state: read(Step {
                state: serde_json::from_str(&plain).unwrap(),
            })
            .state
            .at(Some(Clock::fixed())),
        });
        assert_eq!(dated.state.clock, Some(Clock::fixed()));
        assert_eq!(serde_json::to_string(&dated.state).unwrap(), plain);
    }

    #[test]
    fn the_json_is_a_plain_map_until_the_last_row_goes() {
        let mut table = Table::new_sync();
        table.insert_mut(10, record(10));
        table.insert_mut(9, record(9));
        let plain =
            r#"{"9":{"version":9,"fields":{"id":9}},"10":{"version":10,"fields":{"id":10}}}"#;
        assert_eq!(serde_json::to_string(&table).unwrap(), plain);
        assert!(table.delete(10));
        let gone = r#"{"9":{"version":9,"fields":{"id":9}},"last":10}"#;
        assert_eq!(serde_json::to_string(&table).unwrap(), gone);
        let read: Table = serde_json::from_str(gone).unwrap();
        assert_eq!((read.size(), read.next()), (1, 11));
        for bad in [r#"{"last":0}"#, r#"{"a":{"version":1,"fields":{}}}"#] {
            assert!(serde_json::from_str::<Table>(bad).is_err(), "{bad}");
        }
        let under = r#"{"9":{"version":9,"fields":{"id":9}},"last":9}"#;
        assert!(serde_json::from_str::<Table>(under).is_err());
    }
}
