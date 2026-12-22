//! The cells of one row. The rows of a table share the names of its columns,
//! so a row takes less room, and finding a column takes no search through text.
//! Everything that reads or writes it sees a map from name to value.
use super::Row;
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap};
use serde_json::Value;
use std::{fmt, ops::Index, sync::Arc};

/// The first seven bytes of a name and its length. Two short names are the same
/// if these are, and most others differ in it.
pub(crate) fn tag(name: &str) -> u64 {
    let first = name.bytes().take(SHORT);
    let tag = first.fold(0, |tag, byte| tag << 8 | u64::from(byte));
    tag << 8 | name.len().min(255) as u64
}

const SHORT: usize = 7;

/// Whether two names are the same, where their tags are known.
pub(crate) fn same(a: (u64, &str), b: (u64, &str)) -> bool {
    a.0 == b.0 && (a.1.len() <= SHORT || a.1 == b.1)
}

/// In the order of the names, each with its tag.
type Names = Arc<[(u64, String)]>;

#[derive(Clone, Default)]
pub struct Cells {
    names: Names,
    values: Vec<Value>,
}

impl Cells {
    pub(crate) fn find(&self, tag: u64, name: &str) -> Option<&Value> {
        let mut names = self.names.iter();
        let at = names.position(|(other, text)| same((*other, text), (tag, name)))?;
        self.values.get(at)
    }

    fn place(&self, name: &str) -> Option<usize> {
        let tag = tag(name);
        let mut names = self.names.iter();
        names.position(|(other, text)| same((*other, text), (tag, name)))
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.find(tag(name), name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Value> {
        let at = self.place(name)?;
        self.values.get_mut(at)
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.place(name).is_some()
    }

    /// Add a column to this row alone, or give it another value.
    pub fn insert(&mut self, name: String, value: Value) -> Option<Value> {
        if let Some(cell) = self.get_mut(&name) {
            return Some(std::mem::replace(cell, value));
        }
        let at = self.names.partition_point(|(_, other)| *other < name);
        let mut names = self.names.to_vec();
        names.insert(at, (tag(&name), name));
        self.names = names.into();
        self.values.insert(at, value);
        None
    }

    pub fn remove(&mut self, name: &str) -> Option<Value> {
        let at = self.place(name)?;
        let mut names = self.names.to_vec();
        names.remove(at);
        self.names = names.into();
        Some(self.values.remove(at))
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.names.iter().map(|(_, name)| name)
    }

    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.values.iter()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.keys().zip(&self.values)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&String, &mut Value)> {
        self.names
            .iter()
            .map(|(_, name)| name)
            .zip(&mut self.values)
    }

    /// Have the names only once for rows with the same columns.
    pub(super) fn share(&mut self, other: &Self) {
        if !Arc::ptr_eq(&self.names, &other.names) && self.names == other.names {
            self.names = other.names.clone();
        }
    }
}

/// One column, for somebody who goes through many rows. It is in the same
/// place in all rows that share their names.
pub(super) struct Column<'c> {
    name: &'c str,
    names: Names,
    at: usize,
}

impl<'c> Column<'c> {
    pub fn new(name: &'c str) -> Self {
        Self {
            name,
            names: Names::default(),
            at: usize::MAX,
        }
    }

    pub fn of<'r>(&mut self, cells: &'r Cells) -> &'r Value {
        if !Arc::ptr_eq(&self.names, &cells.names) {
            self.at = cells.place(self.name).unwrap_or(usize::MAX);
            self.names = cells.names.clone();
        }
        let name = self.name;
        let cell = cells.values.get(self.at);
        cell.unwrap_or_else(|| panic!("no column {name}"))
    }
}

impl<Q: AsRef<str> + ?Sized> Index<&Q> for Cells {
    type Output = Value;
    fn index(&self, name: &Q) -> &Value {
        let name = name.as_ref();
        self.get(name).unwrap_or_else(|| panic!("no column {name}"))
    }
}

impl Eq for Cells {}

impl PartialEq for Cells {
    fn eq(&self, other: &Self) -> bool {
        (Arc::ptr_eq(&self.names, &other.names) || self.names == other.names)
            && self.values == other.values
    }
}

/// What a type needs to be checked against the columns of a table.
pub(crate) trait Columns {
    fn cell(&self, name: &str) -> Option<&Value>;
    fn columns(&self) -> impl Iterator<Item = &String>;
}

impl Columns for Row {
    fn cell(&self, name: &str) -> Option<&Value> {
        self.get(name)
    }
    fn columns(&self) -> impl Iterator<Item = &String> {
        self.keys()
    }
}

impl Columns for Cells {
    fn cell(&self, name: &str) -> Option<&Value> {
        self.get(name)
    }
    fn columns(&self) -> impl Iterator<Item = &String> {
        self.keys()
    }
}

impl From<Row> for Cells {
    fn from(row: Row) -> Self {
        row.into_iter().collect()
    }
}

impl From<&Cells> for Row {
    fn from(cells: &Cells) -> Self {
        cells
            .iter()
            .map(|(name, it)| (name.clone(), it.clone()))
            .collect()
    }
}

/// From names in their order, without one that is there twice.
impl FromIterator<(String, Value)> for Cells {
    fn from_iter<I: IntoIterator<Item = (String, Value)>>(cells: I) -> Self {
        let cells = cells.into_iter().map(|(name, it)| ((tag(&name), name), it));
        let (names, values): (Vec<_>, _) = cells.unzip();
        Self {
            names: names.into(),
            values,
        }
    }
}

impl fmt::Debug for Cells {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl Serialize for Cells {
    fn serialize<S: Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        let mut map = out.serialize_map(Some(self.len()))?;
        for (name, value) in self.iter() {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Cells {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Row::deserialize(from).map(Self::from)
    }
}
