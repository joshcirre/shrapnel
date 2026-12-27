//! Finding the rows that hold one value without looking at every other row.
//! What comes of it is always what looking at all of them would give, only the
//! work is less.
use super::*;
use crate::language::{Builtin, Display};
use crate::runtime::state::{Places, among, hash};

/// With fewer rows than this, looking at all of them is as quick as it gets.
const SMALL: usize = 16;

/// Tests compare with a machine that always looks at every row.
#[cfg(not(test))]
const fn plain() -> bool {
    false
}
#[cfg(test)]
use tests::plain;

/// The rows of one table by what they hold in one column, or in a few of them
/// together, such as `category,month`.
pub(super) struct Index {
    table: String,
    column: String,
    /// The steps that went into looking for rows without it.
    spent: usize,
    /// Whether this decision or page has paid for it.
    paid: bool,
    /// Until a row of the table changes.
    places: Option<Places>,
}

impl Index {
    fn new(table: &str, column: &str) -> Self {
        Self {
            table: table.into(),
            column: column.into(),
            spent: 0,
            paid: false,
            places: None,
        }
    }

    fn is(&self, table: &str, column: &str) -> bool {
        self.table == table && self.column == column
    }
}

/// A column, and the value that a row needs in it.
pub(super) type Side<'s> = (&'s str, Cow<'s, Value>);

/// The rows that can fit, as they were when somebody started to look.
pub(super) struct Found<'s> {
    rows: Table,
    /// The IDs of those rows. Without them it is every row of the table.
    picked: Option<Vec<i64>>,
    /// Among all the rows, what those that can fit have in common.
    sides: Vec<Side<'s>>,
}

/// The IDs of the rows with this hash.
fn with(places: &Places, hash: u64) -> impl Iterator<Item = i64> {
    let ids = places.range((hash, i64::MIN)..=(hash, i64::MAX));
    ids.map(|((_, id), ())| *id)
}

enum Either<A, P> {
    All(A),
    Picked(P),
}

impl<T, A: Iterator<Item = T>, P: Iterator<Item = T>> Iterator for Either<A, P> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        match self {
            Self::All(rows) => rows.next(),
            Self::Picked(rows) => rows.next(),
        }
    }
}

impl Found<'_> {
    /// In the order of their IDs.
    pub(super) fn iter(&self) -> impl Iterator<Item = &Record> {
        match &self.picked {
            None => Either::All(self.rows.values()),
            Some(ids) => Either::Picked(ids.iter().map(|id| &self.rows[id])),
        }
    }

    /// Whether this row can't fit. Nobody paid for looking at it.
    pub(super) fn excludes(&self, row: &Record) -> bool {
        let mut sides = self.sides.iter();
        sides.any(|(column, value)| row.fields[*column] != **value)
    }
}

impl Machine<'_> {
    /// Whether there is nothing to gain for this table.
    pub(super) fn small(&self, table: &str) -> bool {
        self.state[table].size() < SMALL || plain()
    }

    /// The rows to look at when all of these have to hold, next to whatever
    /// else does. It counts as reading the table, since a new row can fit too.
    ///
    /// The first time it goes through all rows. An index costs as much, so it
    /// is only made once going without has cost that too. No lookup ever costs
    /// more than one step for each row of the table.
    ///
    /// Rows by a few columns together only cost those that fit all of them.
    /// That index never adds a step to what the lookup takes without it.
    ///
    /// To find the rows can be quicker than what it counts for. `free` is for
    /// who does nothing that counts with a row that doesn't fit.
    pub(super) fn lookup<'s>(
        &mut self,
        table: &str,
        sides: &[Side<'s>],
        free: bool,
    ) -> Result<Found<'s>> {
        self.reads_all(table);
        let mut found = Found {
            rows: self.state[table].clone(),
            picked: None,
            sides: vec![],
        };
        let size = found.rows.size();
        if sides.is_empty() || self.small(table) {
            self.spend(size)?;
            return Ok(found);
        }
        let together = self.together(table, sides);
        if let Some((at, hash)) = together
            && self.indexes[at].paid
        {
            // They have paid by now too, with the lookups that led to this.
            for (column, _) in sides {
                let own = self.index(table, column);
                self.indexes[own].paid = true;
            }
            let index = &mut self.indexes[at];
            if index.places.is_none() {
                index.places = found.rows.places(&index.column, true);
            }
            let places = index.places.iter();
            let ids: Vec<_> = places.flat_map(|places| with(places, hash)).collect();
            self.spend(ids.len())?;
            self.pick(&mut found, sides.to_vec(), ids);
            return Ok(found);
        }
        let used: Vec<_> = sides.iter().map(|side| self.index(table, side.0)).collect();
        // Two conditions can be about one column.
        let twice = |place: usize| used[..place].contains(&used[place]);
        let mut made = false;
        for &at in &used {
            let index = &mut self.indexes[at];
            if !index.paid && index.spent >= size {
                index.paid = true;
                made = true;
            }
            if index.places.is_none() && (index.paid || free && self.trace.is_none()) {
                index.places = found.rows.places(&index.column, index.paid);
            }
        }
        let fewest = self.fewest(sides, &used, true);
        let known = fewest.is_some();
        let count = fewest.as_ref().map_or(size, |(_, ids)| ids.len());
        let cost = if made { size } else { count };
        self.spend(cost)?;
        if let Some((at, _)) = together {
            let index = &mut self.indexes[at];
            index.spent += cost;
            index.paid = index.spent >= size;
        }
        if let Some((side, ids)) = fewest {
            self.pick(&mut found, vec![side], ids);
        }
        for (place, &at) in used.iter().enumerate() {
            if !twice(place) {
                self.indexes[at].spent += cost;
            }
        }
        if !known && free && self.trace.is_none() {
            let fewest = self.fewest(sides, &used, false).map(|(_, ids)| ids);
            found.picked = fewest.filter(|ids| ids.len() <= size / 4);
        }
        Ok(found)
    }

    /// The place of the index on this column, or on these.
    fn index(&mut self, table: &str, column: &str) -> usize {
        let mut indexes = self.indexes.iter();
        let known = indexes.position(|index| index.is(table, column));
        known.unwrap_or_else(|| {
            self.indexes.push(Index::new(table, column));
            self.indexes.len() - 1
        })
    }

    /// The index on all of these columns together, and what to look for in it.
    fn together(&mut self, table: &str, sides: &[Side<'_>]) -> Option<(usize, u64)> {
        let mut sides: Vec<_> = sides.iter().collect();
        sides.sort_unstable_by_key(|(column, _)| *column);
        // Two conditions can be about one column.
        if sides.len() < 2 || sides.windows(2).any(|two| two[0].0 == two[1].0) {
            return None;
        }
        let columns: Vec<_> = sides.iter().map(|(column, _)| *column).collect();
        let hash = among(sides.iter().map(|(_, value)| hash(value)));
        Some((self.index(table, &columns.join(",")), hash))
    }

    /// Take the rows that these sides have in common.
    fn pick<'s>(&mut self, found: &mut Found<'s>, sides: Vec<Side<'s>>, ids: Vec<i64>) {
        let (size, count) = (found.rows.size(), ids.len());
        // A trace notes every row. So much of that is free as a decision
        // could do before there was an index.
        let noted = self.trace.is_some() && self.notes > 0;
        if noted {
            self.notes = self.notes.saturating_sub(size - count);
        }
        // Finding a row by its ID takes longer than going on to the next.
        if noted || count > size / 4 {
            found.sides = sides;
        } else {
            found.picked = Some(ids);
        }
    }

    /// The side that the fewest rows are on, and their IDs. It can be among
    /// the ones that somebody paid for, or among all that are known. `used`
    /// says which index each side has.
    fn fewest<'s>(
        &self,
        sides: &[Side<'s>],
        used: &[usize],
        paid: bool,
    ) -> Option<(Side<'s>, Vec<i64>)> {
        let mut walks: Vec<_> = sides
            .iter()
            .zip(used)
            .filter_map(|(side, at)| {
                let index = &self.indexes[*at];
                let places = index.places.as_ref().filter(|_| index.paid || !paid)?;
                let hash = hash(&side.1);
                Some((side, with(places, hash), vec![]))
            })
            .collect();
        // They take turns, so a long one takes no more time than the shortest.
        while !walks.is_empty() {
            for (side, walk, ids) in &mut walks {
                match walk.next() {
                    Some(id) => ids.push(id),
                    None => return Some((side.clone(), std::mem::take(ids))),
                }
            }
        }
        None
    }

    /// The rows of a table, to change them. What was found in it can be wrong
    /// from now on. The table itself knows how to find them then.
    pub(super) fn rows_mut(&mut self, table: &str) -> &mut Table {
        self.totals.clear();
        for index in self.indexes.iter_mut().filter(|it| it.table == table) {
            index.places = None;
        }
        self.state.to_mut().get_mut(table).expect("a known table")
    }

    /// Let a trace see what a row would have done that is left out. It has
    /// steps of its own for that, so being watched never stops a decision.
    pub(super) fn aside<T>(&mut self, look: impl FnOnce(&mut Self) -> Result<T>) {
        if self.trace.is_some() && self.notes > 0 {
            let budget = std::mem::replace(&mut self.budget, self.notes);
            // It sees all that a row asks for, and not only the first time.
            let once = std::mem::take(&mut self.once);
            let limits = self.limits.clone();
            let seen = look(self);
            self.once = once;
            self.limits = limits;
            let left = std::mem::replace(&mut self.budget, budget);
            self.notes = if seen.is_ok() { left } else { 0 };
        }
    }
}

/// A loop over rows, such as `for x in t where x.n == n`.
struct Loop<'e> {
    name: &'e str,
    /// What runs between one row and the next.
    body: &'e [Step],
}

impl Machine<'_> {
    /// Remember to work out the parts of a condition only once that are the
    /// same for every row. The first row that gets there still does it, so
    /// nothing else fails, reads a table or asks for the time.
    pub(super) fn settle(&mut self, table: &str, name: &str, test: &Expr) {
        if self.state[table].size() > 1 && !plain() && self.same(test, name) && !bare(test) {
            self.once.push((Trace::key(test), None));
        }
    }

    /// Whether this is the same for every row. If not, it keeps the parts
    /// that are.
    fn same(&mut self, expr: &Expr, name: &str) -> bool {
        let mark = self.once.len();
        let mut same = match expr {
            Expr::Ref(key) => key.root().1 != name,
            Expr::Call(function, _) => *function != Builtin::Random,
            Expr::Invoke(function, _) => self.app.functions[function].steady(),
            Expr::Insert(..) => false,
            _ => true,
        };
        parts(expr, &mut |part| {
            if !self.same(part, name) {
                same = false;
            } else if !bare(part) {
                self.once.push((Trace::key(part), None));
            }
        });
        if same {
            self.once.truncate(mark);
        }
        same
    }

    /// The parts of a loop's condition that a row has to fit to be of any use,
    /// as long as nobody can tell that the other rows were left out.
    pub(super) fn sides<'e>(
        &mut self,
        table: &str,
        (name, test, body): (&'e str, &'e Expr, &'e [Step]),
        vars: &Locals<'_, '_>,
    ) -> Vec<Side<'e>> {
        let mut sides = vec![];
        if self.small(table) {
            return sides;
        }
        let around = Loop { name, body };
        let mut parts = vec![];
        chain(test, &mut parts);
        for (place, part) in parts.into_iter().enumerate() {
            let side = around.side(part);
            // Every row gets to the first part, so that one can do anything.
            let side = side.filter(|(_, value)| {
                around.fixed(value) || place == 0 && self.kept(value).is_some()
            });
            if let Some((column, value)) = side {
                match self.ahead(value, place == 0, vars) {
                    Some(value) => sides.push((column, Cow::Owned(value))),
                    None => break,
                }
            } else if !around.harmless(part, self, vars) {
                break;
            }
        }
        sides
    }

    /// Where it is among the parts to work out only once.
    fn kept(&self, part: &Expr) -> Option<usize> {
        let key = Trace::key(part);
        self.once.iter().position(|(known, _)| *known == key)
    }

    /// What a condition compares with, before a row asks for it. Nothing if
    /// that fails or can be noticed, unless some row asks for `certain`.
    fn ahead(&mut self, value: &Expr, certain: bool, vars: &Locals<'_, '_>) -> Option<Value> {
        let (budget, trace) = (self.budget, self.trace.take());
        let limits = self.limits.clone();
        let before = (self.projection.daily, self.projection.ticking);
        let once = self.once.len();
        let found = self.eval(value, vars).ok().map(Cow::into_owned);
        self.once.truncate(once);
        self.trace = trace;
        let quiet = before == (self.projection.daily, self.projection.ticking);
        if !certain {
            (self.projection.daily, self.projection.ticking) = before;
        }
        let found = found.filter(|_| certain || quiet);
        match (self.kept(value), &found) {
            // The row that asks for it has to notice what this did.
            (Some(place), None) => self.once[place].1 = None,
            // The rows only have to read it now, so this pays for them. The
            // first one pays for reading it too.
            (Some(_), Some(_)) if certain => {
                self.budget += 1;
                return found;
            }
            _ => {}
        }
        self.budget = budget;
        self.limits = limits;
        found
    }
}

impl<'e> Loop<'e> {
    /// A column, and what it has to be equal to.
    fn side(&self, part: &'e Expr) -> Option<(&'e str, &'e Expr)> {
        static YES: Expr = Expr::Value(Value::Bool(true));
        static NO: Expr = Expr::Value(Value::Bool(false));
        let (left, right) = match part {
            Expr::Compare(left, true, right) => (left.as_ref(), right.as_ref()),
            Expr::Not(left) => (left.as_ref(), &NO),
            left => (left, &YES),
        };
        let (column, value) = match (self.column(left), self.column(right)) {
            (Some(column), _) => (column, right),
            (_, Some(column)) => (column, left),
            _ => return None,
        };
        Some((column, value))
    }

    fn column(&self, expr: &'e Expr) -> Option<&'e str> {
        let Expr::Ref(key) = expr else { return None };
        let column = key.strip_prefix(self.name)?.strip_prefix('.')?;
        (!column.contains(['.', '$'])).then_some(column)
    }

    /// Whether it is the same for every row, and takes no time to work out.
    fn fixed(&self, value: &Expr) -> bool {
        match value {
            Expr::Value(_) => true,
            Expr::Ref(key) => {
                let name = key.root().1;
                name != self.name && !sets(self.body, name)
            }
            Expr::Template(parts) => parts.iter().all(|part| self.fixed(part)),
            Expr::Binary(a, _, b) | Expr::Dated(a, _, b) | Expr::Otherwise(a, b) => {
                self.fixed(a) && self.fixed(b)
            }
            Expr::Call(
                Builtin::Random
                | Builtin::Split
                | Builtin::Replace
                | Builtin::ReadCsv
                | Builtin::Repeat
                | Builtin::PadLeft
                | Builtin::PadRight
                | Builtin::Sorted
                | Builtin::Tally,
                _,
            ) => false,
            Expr::Call(_, args) => args.iter().all(|arg| self.fixed(arg)),
            _ => false,
        }
    }

    /// Whether working it out for a row can neither fail nor be noticed.
    fn harmless(&self, part: &Expr, machine: &mut Machine<'_>, vars: &Locals<'_, '_>) -> bool {
        use Builtin::*;
        let mut each = |parts: &[&Expr]| {
            let mut parts = parts.iter();
            parts.all(|part| self.harmless(part, machine, vars))
        };
        match part {
            Expr::Value(_) | Expr::Ref(_) => true,
            Expr::Not(value) => each(&[value]),
            Expr::Compare(a, _, b) | Expr::Logic(a, _, b) | Expr::Otherwise(a, b) => each(&[a, b]),
            Expr::Binary(a, op, b) | Expr::Dated(a, op, b)
                if matches!(op.as_str(), "<" | "<=" | ">" | ">=") =>
            {
                each(&[a, b])
            }
            Expr::Call(
                Lower | Upper | Trim | Contains | StartsWith | EndsWith | Year | Month | Day
                | Weekday | Hour | Minute,
                args,
            ) => args.iter().all(|arg| each(&[arg])),
            _ => self.fixed(part) && machine.ahead(part, false, vars).is_some(),
        }
    }
}

/// The parts joined by `and`, in the order they are worked out.
fn chain<'e>(test: &'e Expr, parts: &mut Vec<&'e Expr>) {
    match test {
        Expr::Logic(left, true, right) => {
            chain(left, parts);
            chain(right, parts);
        }
        part => parts.push(part),
    }
}

/// Whether there is nothing to work out in here.
fn bare(expr: &Expr) -> bool {
    match expr {
        Expr::Value(_) | Expr::Ref(_) => true,
        Expr::Template(parts) => matches!(parts.as_slice(), [Expr::Value(_)]),
        _ => false,
    }
}

impl<'a> Machine<'a> {
    /// Go back to these rows, as if nothing had happened since.
    pub(super) fn go_back(&mut self, rows: Cow<'a, State>) {
        self.totals.clear();
        for index in &mut self.indexes {
            index.places = None;
        }
        self.state = rows;
    }
}

/// Look at each expression that is directly in this one. If one of them ever
/// changes a row, it can't be the same for every row of a loop.
fn parts<'e>(expr: &'e Expr, look: &mut dyn FnMut(&'e Expr)) {
    match expr {
        Expr::Value(_) | Expr::Ref(_) | Expr::Sum(..) | Expr::Count(_, None) => {}
        Expr::Not(a)
        | Expr::Len(a)
        | Expr::Grouped(a)
        | Expr::Part(a, _)
        | Expr::Named(a, _)
        | Expr::Got(_, a, _)
        | Expr::Count(_, Some((_, a))) => look(a),
        Expr::Compare(a, _, b)
        | Expr::Logic(a, _, b)
        | Expr::Binary(a, _, b)
        | Expr::Dated(a, _, b)
        | Expr::Otherwise(a, b)
        | Expr::Range(a, b)
        | Expr::Item(a, b)
        | Expr::Join(a, b) => {
            look(a);
            look(b);
        }
        Expr::ReplaceOnce(a, b, c) => [a, b, c].into_iter().for_each(|part| look(part)),
        Expr::Among(_, _, filters) | Expr::Extreme(_, _, _, filters) => {
            filters.iter().for_each(|filter| look(&filter.value));
        }
        Expr::Template(items) | Expr::List(items) | Expr::Call(_, items) => {
            items.iter().for_each(look);
        }
        Expr::Invoke(_, args) | Expr::Record(args) | Expr::Insert(_, args) => {
            args.iter().for_each(|(_, value)| look(value));
        }
    }
}

/// Whether something in here gives this `var` another value.
fn sets(steps: &[Step], name: &str) -> bool {
    let within = |body: &[Step]| sets(body, name);
    steps.iter().any(|step| match step {
        Step::Set(other, _) => other == name,
        Step::If(_, yes, no) => within(yes) || within(no),
        Step::For(_, _, body) | Step::ForRows(_, _, body) => within(body),
        Step::Each(each) => within(&each.body),
        Step::Render(display) => match display.as_ref() {
            Display::Audience(_, body)
            | Display::Group(_, _, body)
            | Display::Section(_, body)
            | Display::Table(_, body)
            | Display::Row(_, _, body)
            | Display::Named(_, _, body)
            | Display::Save { body, .. } => within(body),
            Display::Copy(..)
            | Display::Link(..)
            | Display::Address(..)
            | Display::Image(..)
            | Display::Rule
            | Display::Fact(..)
            | Display::Evidence(..)
            | Display::Metric(..)
            | Display::Bar { .. }
            | Display::Amount { .. }
            | Display::Clip(..)
            | Display::Notify(_)
            | Display::Button { .. }
            | Display::Use(..) => false,
        },
        Step::Bind(..)
        | Step::Fail(_)
        | Step::Return(_)
        | Step::Break
        | Step::Continue
        | Step::Await(..)
        | Step::Get(..)
        | Step::Require(..)
        | Step::Update(..)
        | Step::Insert(..)
        | Step::Added(..)
        | Step::Delete(..)
        | Step::Emit(..)
        | Step::Do(_)
        | Step::Say(_)
        | Step::Fuse(..) => false,
    })
}

#[cfg(test)]
mod tests;
