//! A map in the order of its keys, in blocks of a few dozen. Copies share every
//! block that didn't change, and to go through all of it is as quick as it is
//! for a list.
#[cfg(feature = "native")]
use std::cmp::Ordering;
use std::{
    fmt,
    ops::{Index, RangeInclusive},
    slice,
    sync::Arc,
};

/// The most that one block has.
const MOST: usize = 64;

type Block<K, V> = Arc<Vec<(K, V)>>;

#[derive(Clone)]
pub struct Sorted<K, V> {
    /// Each with its first key. None of them is empty.
    blocks: Arc<Vec<(K, Block<K, V>)>>,
    size: usize,
}

impl<K, V> Default for Sorted<K, V> {
    fn default() -> Self {
        Self {
            blocks: Arc::default(),
            size: 0,
        }
    }
}

impl<K: Copy + Ord, V: Clone> Sorted<K, V> {
    /// Out of entries that are in order, each with another key.
    pub fn of(entries: Vec<(K, V)>) -> Self {
        let size = entries.len();
        let blocks = entries.chunks(MOST * 3 / 4);
        let blocks = blocks.map(|block| (block[0].0, Arc::new(block.to_vec())));
        Self {
            blocks: Arc::new(blocks.collect()),
            size,
        }
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    /// Whether nobody changed either of them since one was a copy of the other.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.blocks, &other.blocks) || self.is_empty() && other.is_empty()
    }

    /// Whether both have the same entries. It takes no look at a block that
    /// they have together.
    #[cfg(feature = "sessions")]
    pub fn same(&self, other: &Self, equal: impl Fn(&V, &V) -> bool) -> bool {
        if self.ptr_eq(other) || self.size != other.size {
            return self.size == other.size;
        }
        let [mut ours, mut theirs] = [self, other].map(|it| it.blocks.iter());
        let mut a: &[(K, V)] = &[];
        let mut b = a;
        loop {
            if a.is_empty() {
                let Some((_, block)) = ours.next() else {
                    return true;
                };
                a = block;
            }
            if b.is_empty() {
                let Some((_, block)) = theirs.next() else {
                    return false;
                };
                b = block;
            }
            let both = a.len().min(b.len());
            let ((left, after), (right, behind)) = (a.split_at(both), b.split_at(both));
            let mut pairs = left.iter().zip(right);
            if !std::ptr::eq(left, right) && !pairs.all(|(a, b)| a.0 == b.0 && equal(&a.1, &b.1)) {
                return false;
            }
            (a, b) = (after, behind);
        }
    }

    /// The keys in blocks that they don't have together. Everything else is one
    /// and the same entry in both.
    #[cfg(feature = "native")]
    pub fn apart(&self, other: &Self) -> Vec<K> {
        let mut keys = vec![];
        let [mut ours, mut theirs] = [self, other].map(|it| it.blocks.iter().peekable());
        loop {
            let order = match (ours.peek(), theirs.peek()) {
                (None, None) => break,
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some((a, _)), Some((b, _))) => a.cmp(b),
            };
            let ours = ours.next_if(|_| order.is_le());
            let theirs = theirs.next_if(|_| order.is_ge());
            if let (Some((_, a)), Some((_, b))) = (ours, theirs)
                && Arc::ptr_eq(a, b)
            {
                continue;
            }
            let both = ours.into_iter().chain(theirs);
            keys.extend(both.flat_map(|(_, block)| block.iter().map(|(key, _)| *key)));
        }
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// The block that a key is in, and where in there. Without one, that is
    /// where it would go.
    fn place(&self, key: &K) -> (usize, Result<usize, usize>) {
        let after = self.blocks.partition_point(|(first, _)| first <= key);
        let at = after.saturating_sub(1);
        let found = self.blocks.get(at).map_or(Err(0), |(_, block)| {
            block.binary_search_by(|(other, _)| other.cmp(key))
        });
        (at, found)
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let (at, found) = self.place(key);
        let found = found.ok()?;
        Some(&self.blocks[at].1[found].1)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.place(key).1.is_ok()
    }

    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        let (at, found) = self.place(key);
        let found = found.ok()?;
        let (_, block) = &mut Arc::make_mut(&mut self.blocks)[at];
        Some(&mut Arc::make_mut(block)[found].1)
    }

    pub fn insert_mut(&mut self, key: K, value: V) {
        let (at, found) = self.place(&key);
        let blocks = Arc::make_mut(&mut self.blocks);
        let last = at + 1 >= blocks.len();
        let Some((first, block)) = blocks.get_mut(at) else {
            blocks.push((key, Arc::new(vec![(key, value)])));
            self.size = 1;
            return;
        };
        let place = match found {
            Ok(there) => {
                Arc::make_mut(block)[there].1 = value;
                return;
            }
            Err(place) => place,
        };
        self.size += 1;
        // Most new rows come after all others. They leave full blocks behind.
        if block.len() == MOST && last && place == MOST {
            blocks.push((key, Arc::new(vec![(key, value)])));
            return;
        }
        if Arc::get_mut(block).is_none() {
            let mut own = Vec::with_capacity(block.len() + 1);
            own.extend_from_slice(block);
            *block = Arc::new(own);
        }
        let own = Arc::make_mut(block);
        own.insert(place, (key, value));
        *first = own[0].0;
        if own.len() > MOST {
            let rest = own.split_off(own.len() / 2);
            blocks.insert(at + 1, (rest[0].0, Arc::new(rest)));
        }
    }

    pub fn remove_mut(&mut self, key: &K) -> bool {
        let (at, Ok(found)) = self.place(key) else {
            return false;
        };
        self.size -= 1;
        let blocks = Arc::make_mut(&mut self.blocks);
        let (first, block) = &mut blocks[at];
        let own = Arc::make_mut(block);
        own.remove(found);
        let left = own.len();
        if let Some((key, _)) = own.first() {
            *first = *key;
        }
        // A few left over go to the block before it, so there never are many
        // blocks with next to nothing in them.
        let room = at > 0 && blocks[at - 1].1.len() + left <= MOST / 2;
        if left == 0 || left < MOST / 4 && room {
            let (_, rest) = blocks.remove(at);
            if left > 0 {
                Arc::make_mut(&mut blocks[at - 1].1).extend_from_slice(&rest);
            }
        }
        true
    }

    pub fn first(&self) -> Option<(&K, &V)> {
        self.iter().next()
    }

    pub fn last(&self) -> Option<(&K, &V)> {
        self.iter().next_back()
    }

    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter {
            blocks: self.blocks.iter(),
            front: [].iter(),
            back: [].iter(),
        }
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }

    /// All from one key up to another.
    pub fn range(&self, keys: RangeInclusive<K>) -> impl Iterator<Item = (&K, &V)> {
        let (first, last) = keys.into_inner();
        let (at, found) = self.place(&first);
        let from = found.unwrap_or_else(|place| place);
        let block = self
            .blocks
            .get(at)
            .map_or(&[][..], |(_, block)| &block[from..]);
        let rest = Iter {
            blocks: self.blocks[self.blocks.len().min(at + 1)..].iter(),
            front: block.iter(),
            back: [].iter(),
        };
        rest.take_while(move |(key, _)| **key <= last)
    }
}

pub struct Iter<'a, K, V> {
    blocks: slice::Iter<'a, (K, Block<K, V>)>,
    front: slice::Iter<'a, (K, V)>,
    back: slice::Iter<'a, (K, V)>,
}

impl<'a, K, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((key, value)) = self.front.next() {
                return Some((key, value));
            }
            let Some((_, block)) = self.blocks.next() else {
                return self.back.next().map(|(key, value)| (key, value));
            };
            self.front = block.iter();
        }
    }
}

impl<K, V> DoubleEndedIterator for Iter<'_, K, V> {
    fn next_back(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((key, value)) = self.back.next_back() {
                return Some((key, value));
            }
            let Some((_, block)) = self.blocks.next_back() else {
                return self.front.next_back().map(|(key, value)| (key, value));
            };
            self.back = block.iter();
        }
    }
}

impl<'a, K: Copy + Ord, V: Clone> IntoIterator for &'a Sorted<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = Iter<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<K: Copy + Ord + fmt::Debug, V: Clone> Index<&K> for Sorted<K, V> {
    type Output = V;
    fn index(&self, key: &K) -> &V {
        self.get(key)
            .unwrap_or_else(|| panic!("nothing at {key:?}"))
    }
}

impl<K: Copy + Ord + fmt::Debug, V: Clone + fmt::Debug> fmt::Debug for Sorted<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The same steps on this and on the map of the standard library. Every
    /// copy on the way has to stay what it was.
    #[test]
    fn it_does_what_any_map_does_and_copies_stay_the_same() {
        let mut seed = 1_u64;
        let mut random = |most: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % most
        };
        for round in 0..60 {
            let keys = [5, 60, 400, 3_000][round % 4];
            let (mut ours, mut known) = (Sorted::default(), BTreeMap::new());
            let mut copies = vec![];
            for step in 0..4_000 {
                let key = random(keys) as i64;
                // Now and then more go out than come in.
                let out = if step / 800 % 2 == 1 { 7 } else { 2 };
                match random(10) {
                    n if n < out => {
                        assert_eq!(ours.remove_mut(&key), known.remove(&key).is_some());
                    }
                    n if n < 8 => {
                        let key = if random(3) == 0 { step + 10_000 } else { key };
                        ours.insert_mut(key, step);
                        known.insert(key, step);
                    }
                    _ => {
                        let other = ours.get_mut(&key).map(|it| std::mem::replace(it, -step));
                        assert_eq!(
                            other,
                            known.get_mut(&key).map(|it| std::mem::replace(it, -step))
                        );
                    }
                }
                assert_eq!(ours.get(&key), known.get(&key));
                assert_eq!(
                    (ours.size(), ours.is_empty()),
                    (known.len(), known.is_empty())
                );
                assert_eq!(ours.last(), known.last_key_value());
                if random(200) == 0 {
                    copies.push((ours.clone(), known.clone()));
                    assert!(copies.last().unwrap().0.ptr_eq(&ours));
                }
            }
            let again = known.iter().map(|(key, it)| (*key, *it)).collect();
            copies.push((Sorted::of(again), known.clone()));
            copies.push((ours, known));
            for (ours, known) in &copies {
                assert!(ours.iter().eq(known));
                assert!(ours.iter().rev().eq(known.iter().rev()));
                assert_eq!(ours.first(), known.first_key_value());
                for (_, block) in ours.blocks.iter() {
                    assert!((1..=MOST).contains(&block.len()));
                }
                assert!(
                    ours.blocks
                        .iter()
                        .all(|(first, block)| *first == block[0].0)
                );
                #[cfg(feature = "native")]
                if let Some((other, pairs)) = copies.get(random(copies.len() as u64) as usize) {
                    let apart = ours.apart(other);
                    assert!(apart.is_sorted() && apart == other.apart(ours));
                    let all = known.keys().chain(pairs.keys());
                    let differ = all.filter(|key| known.get(key) != pairs.get(key));
                    assert!(
                        differ
                            .into_iter()
                            .all(|key| apart.binary_search(key).is_ok())
                    );
                    let there = |key| known.contains_key(key) || pairs.contains_key(key);
                    assert!(apart.iter().all(there));
                    assert!(!ours.ptr_eq(other) || apart.is_empty());
                }
                // Put together in another order, so it has other blocks.
                let mut again = Sorted::default();
                known
                    .iter()
                    .rev()
                    .for_each(|(key, it)| again.insert_mut(*key, *it));
                assert!(ours.same(&again, i64::eq) && again.same(ours, i64::eq));
                if let Some(key) = known.keys().nth(random(known.len().max(1) as u64) as usize) {
                    for copy in [ours, &again] {
                        let mut other = copy.clone();
                        *other.get_mut(key).unwrap() += 1;
                        assert!(!ours.same(&other, i64::eq) && !other.same(ours, i64::eq));
                        other.remove_mut(key);
                        assert!(!ours.same(&other, i64::eq) && !other.same(ours, i64::eq));
                        other.insert_mut(-1, 0);
                        assert!(!ours.same(&other, i64::eq) && !other.same(ours, i64::eq));
                        other.remove_mut(&-1);
                        other.insert_mut(*key, known[key]);
                        assert!(ours.same(&other, i64::eq) && other.same(ours, i64::eq));
                    }
                }
                for _ in 0..20 {
                    let from = random(keys) as i64;
                    let to = from + random(keys) as i64;
                    assert!(ours.range(from..=to).eq(known.range(from..=to)));
                }
                let mut both = ours.iter();
                let mut seen = vec![];
                while let Some((key, _)) = both.next() {
                    seen.push(*key);
                    seen.extend(both.next_back().map(|(key, _)| *key));
                }
                assert_eq!(seen.len(), known.len());
            }
        }
    }
}
