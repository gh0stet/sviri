//! The play queue. Pure bookkeeping, with no audio in it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Identifies one entry of the queue. The same file queued twice has two ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(pub(crate) u64);

/// For passing ids through code that only knows numbers, such as a UI in another language.
impl From<ItemId> for u64 {
    fn from(id: ItemId) -> Self {
        id.0
    }
}

/// An id that is not in the queue does no harm: the player ignores it.
impl From<u64> for ItemId {
    fn from(id: u64) -> Self {
        Self(id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: ItemId,
    pub path: Arc<Path>,
}

impl Item {
    pub(crate) fn new(id: u64, path: PathBuf) -> Self {
        Self { id: ItemId(id), path: path.into() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// What it takes to put a queue back as it was. See [`crate::Player::snapshot`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    /// In their original order, also while shuffled.
    pub items: Vec<Item>,
    /// While shuffled: indexes into `items`, in the order they play.
    pub shuffle: Option<Vec<usize>>,
    /// Index into `items`. `None` only while the queue is empty.
    pub current: Option<usize>,
    /// What autoplay continues with after `items`.
    pub autoplay: Vec<Item>,
}

/// Items in the order they play. Shuffling reorders `items` itself, so what the UI shows is
/// always what comes next.
///
/// The last ones can be from autoplay. They always come after the current item: one that gets
/// played, and those that were skipped to get there, belong to the user's own items from then on.
#[derive(Default)]
pub struct Queue {
    items: Vec<Item>,
    /// Index into `items`. `None` only while the queue is empty.
    current: Option<usize>,
    /// How many of the last `items` are from autoplay.
    autoplay: usize,
    repeat: Repeat,
    /// The order to return to when shuffle is turned off. `None` while it is off.
    unshuffled: Option<Vec<ItemId>>,
    /// The reshuffled order for the next time around, once it has been looked at.
    next_round: Option<Vec<Item>>,
}

impl Queue {
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn current(&self) -> Option<&Item> {
        self.items.get(self.current?)
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    pub fn shuffled(&self) -> bool {
        self.unshuffled.is_some()
    }

    /// How many items at the start are the user's own. The rest is from autoplay.
    pub fn own(&self) -> usize {
        self.items.len() - self.autoplay
    }

    /// Adds what is to play once the user's own items are through. Repeating the queue leaves no
    /// room for that.
    pub fn add_autoplay(&mut self, items: Vec<Item>) {
        if self.current.is_some() && self.repeat != Repeat::All {
            self.autoplay += items.len();
            self.items.extend(items);
        }
    }

    pub fn clear_autoplay(&mut self) {
        self.items.truncate(self.own());
        self.autoplay = 0;
    }

    /// Makes an item from autoplay the last of the user's own.
    pub fn keep(&mut self, id: ItemId) {
        let own = self.own();
        if let Some(from) = self.index_of(id).filter(|&from| from >= own) {
            self.items[own..=from].rotate_right(1);
            self.adopt(own + 1);
        }
    }

    /// Makes the first `count` items the user's own.
    fn adopt(&mut self, count: usize) {
        let own = self.own();
        if count > own {
            if let Some(order) = &mut self.unshuffled {
                order.extend(self.items[own..count].iter().map(|item| item.id));
            }
            self.autoplay = self.items.len() - count;
        }
    }

    /// The same for a single item that already is between the user's own.
    fn adopt_moved(&mut self, id: ItemId) {
        self.autoplay -= 1;
        if let Some(order) = &mut self.unshuffled {
            order.push(id);
        }
    }

    fn adopt_current(&mut self) {
        self.adopt(self.current.map_or(0, |current| current + 1));
    }

    /// Replaces the queue. When shuffle is on, the item at `start` still comes first.
    pub fn replace(&mut self, items: Vec<Item>, start: usize) {
        let shuffled = self.shuffled();
        self.next_round = None;
        self.unshuffled = None;
        self.autoplay = 0;
        self.current = (!items.is_empty()).then(|| start.min(items.len() - 1));
        self.items = items;
        if shuffled {
            self.set_shuffle(true);
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let current = self.current().map(|item| item.id);
        let (own, autoplay) = self.items.split_at(self.own());
        let (mut items, autoplay) = (own.to_vec(), autoplay.to_vec());
        let Some(order) = &self.unshuffled else {
            return Snapshot { items, shuffle: None, current: self.current, autoplay };
        };
        let index: HashMap<ItemId, usize> = order.iter().copied().zip(0..).collect();
        items.sort_by_key(|item| index[&item.id]);
        let shuffle = own.iter().map(|item| index[&item.id]).collect();
        Snapshot { items, shuffle: Some(shuffle), current: current.map(|id| index[&id]), autoplay }
    }

    /// The opposite of [`Queue::snapshot`]. Without a usable shuffle order the queue is not
    /// shuffled.
    pub fn restore(&mut self, saved: Snapshot) {
        let Snapshot { items, shuffle, current, autoplay } = saved;
        let current = current.and_then(|index| items.get(index)).or(items.first()).map(|item| item.id);
        let shuffle = shuffle.filter(|order| {
            let mut sorted = order.clone();
            sorted.sort_unstable();
            sorted.into_iter().eq(0..items.len())
        });
        self.next_round = None;
        self.unshuffled = shuffle.as_ref().map(|_| items.iter().map(|item| item.id).collect());
        self.items = match shuffle {
            Some(order) => order.into_iter().map(|index| items[index].clone()).collect(),
            None => items,
        };
        self.autoplay = 0;
        self.current = current.and_then(|id| self.index_of(id));
        self.add_autoplay(autoplay);
    }

    /// Adds items behind the user's own and in front of what autoplay would play.
    pub fn append(&mut self, items: Vec<Item>) {
        self.insert(self.own(), items);
    }

    pub fn insert_next(&mut self, items: Vec<Item>) {
        self.insert(self.current.map_or(0, |current| current + 1), items);
    }

    fn insert(&mut self, at: usize, new: Vec<Item>) {
        if new.is_empty() {
            return;
        }
        self.next_round = None;
        let own = self.own();
        if let Some(order) = &mut self.unshuffled {
            // After the same neighbour as in the shuffled order, or at the end for an append.
            let before = at.checked_sub(1).filter(|_| at < own).map(|i| self.items[i].id);
            let position = before.and_then(|id| order.iter().position(|&other| other == id));
            let position = position.map_or(order.len(), |i| i + 1);
            order.splice(position..position, new.iter().map(|item| item.id));
        }
        self.items.splice(at..at, new);
        self.current.get_or_insert(0);
    }

    /// Removes an item. If it was the current one, the item after it becomes current, or the
    /// first one after the end.
    pub fn remove(&mut self, id: ItemId) -> Removed {
        let Some(index) = self.index_of(id) else {
            return Removed::Nothing;
        };
        self.next_round = None;
        if index >= self.own() {
            self.autoplay -= 1;
        }
        self.items.remove(index);
        if let Some(order) = &mut self.unshuffled {
            order.retain(|&other| other != id);
        }
        let current = self.current.unwrap_or(0);
        if index < current {
            self.current = Some(current - 1);
        }
        if index != current {
            return Removed::Other;
        }
        let past_end = index == self.items.len();
        self.current = (!self.items.is_empty()).then_some(if past_end { 0 } else { index });
        self.adopt_current();
        match self.items.is_empty() || (past_end && self.repeat != Repeat::All) {
            true => Removed::LastPlaying,
            false => Removed::Current,
        }
    }

    /// Moves an item so that it ends up at `index`. The user's own items stay in front of those from
    /// autoplay, and one of the latter that is moved in between them becomes the user's own.
    pub fn move_to(&mut self, id: ItemId, index: usize) {
        let Some(from) = self.index_of(id) else {
            return;
        };
        self.next_round = None;
        let own = self.own();
        let current = self.current().map(|item| item.id);
        let last = if from < own { own - 1 } else { self.items.len() - 1 };
        let item = self.items.remove(from);
        self.items.insert(index.min(last), item);
        if from >= own && index < own {
            self.adopt_moved(id);
        }
        self.current = current.and_then(|id| self.index_of(id));
    }

    pub fn select(&mut self, id: ItemId) -> bool {
        let index = self.index_of(id);
        self.current = index.or(self.current);
        self.adopt_current();
        index.is_some()
    }

    /// Moves to the first item, ready to start over.
    pub fn rewind(&mut self) {
        self.current = (!self.items.is_empty()).then_some(0);
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
        if repeat == Repeat::All {
            self.clear_autoplay();
        }
    }

    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffled() {
            return;
        }
        self.next_round = None;
        let current = self.current().map(|item| item.id);
        let own = self.own();
        let items = &mut self.items[..own];
        match self.unshuffled.take() {
            None => {
                self.unshuffled = Some(items.iter().map(|item| item.id).collect());
                if let Some(current) = self.current {
                    items.swap(0, current);
                    fastrand::shuffle(&mut items[1..]);
                }
            }
            Some(order) => {
                let position: HashMap<_, _> = order.into_iter().zip(0..).collect();
                items.sort_by_key(|item| position[&item.id]);
            }
        }
        self.current = current.and_then(|id| self.index_of(id));
    }

    /// What plays when the current item ends by itself.
    pub fn after_end(&mut self) -> Option<Item> {
        match self.repeat {
            Repeat::One => self.current().cloned(),
            _ => self.following(),
        }
    }

    /// Moves on after the current item ended by itself. Returns whether there was a next one.
    pub fn advance_after_end(&mut self) -> bool {
        self.repeat == Repeat::One && self.current.is_some() || self.skip_next()
    }

    /// Moves to the next item because the user asked. Repeating one song does not apply.
    pub fn skip_next(&mut self) -> bool {
        if self.following().is_none() {
            return false;
        }
        self.current = self.current.map(|index| index + 1);
        if self.current == Some(self.items.len()) {
            self.current = Some(0);
            if let Some(round) = self.next_round.take() {
                self.items = round;
            }
        }
        self.adopt_current();
        true
    }

    pub fn skip_previous(&mut self) -> bool {
        self.current = match self.current {
            Some(0) if self.repeat == Repeat::All => Some(self.items.len() - 1),
            Some(0) | None => return false,
            Some(index) => Some(index - 1),
        };
        true
    }

    fn following(&mut self) -> Option<Item> {
        let next = self.current? + 1;
        if let Some(item) = self.items.get(next) {
            return Some(item.clone());
        }
        if self.repeat != Repeat::All {
            return None;
        }
        if !self.shuffled() {
            return self.items.first().cloned();
        }
        let round = self.next_round.get_or_insert_with(|| {
            let mut round = self.items.clone();
            fastrand::shuffle(&mut round);
            // Never the same song twice in a row across the boundary.
            if round.len() > 1 && round[0] == self.items[self.items.len() - 1] {
                let other = fastrand::usize(1..round.len());
                round.swap(0, other);
            }
            round
        });
        round.first().cloned()
    }

    fn index_of(&self, id: ItemId) -> Option<usize> {
        self.items.iter().position(|item| item.id == id)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Removed {
    Nothing,
    Other,
    /// The current item was removed and another took its place.
    Current,
    /// The current item was removed and nothing follows it.
    LastPlaying,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(ids: std::ops::Range<u64>) -> Vec<Item> {
        ids.map(|id| Item::new(id, PathBuf::from(format!("/{id}")))).collect()
    }

    fn queue(len: u64, start: usize) -> Queue {
        let mut queue = Queue::default();
        queue.replace(items(0..len), start);
        queue
    }

    fn ids(queue: &Queue) -> Vec<u64> {
        queue.items().iter().map(|item| item.id.0).collect()
    }

    fn current(queue: &Queue) -> Option<u64> {
        queue.current().map(|item| item.id.0)
    }

    /// Plays on by itself for `steps` items, checking that the look-ahead was right each time.
    fn play(queue: &mut Queue, steps: usize) -> Vec<u64> {
        let step = |_| {
            let expected = queue.after_end();
            assert_eq!(queue.advance_after_end(), expected.is_some());
            expected.inspect(|item| assert_eq!(queue.current(), Some(item))).map(|item| item.id.0)
        };
        (0..steps).map_while(step).collect()
    }

    #[test]
    fn plays_through_and_stops_or_repeats() {
        assert_eq!(play(&mut queue(3, 0), 9), [1, 2]);
        let mut all = queue(3, 1);
        all.set_repeat(Repeat::All);
        assert_eq!(play(&mut all, 5), [2, 0, 1, 2, 0]);
        let mut one = queue(3, 1);
        one.set_repeat(Repeat::One);
        assert_eq!(play(&mut one, 3), [1, 1, 1]);
        assert!(one.skip_next());
        assert_eq!(current(&one), Some(2));
        assert!(!one.skip_next());
    }

    #[test]
    fn empty_queue_does_nothing() {
        let mut empty = queue(0, 5);
        for repeat in [Repeat::Off, Repeat::All, Repeat::One] {
            empty.set_repeat(repeat);
            empty.set_shuffle(!empty.shuffled());
            assert!(!empty.skip_next() && !empty.skip_previous() && !empty.advance_after_end());
            assert_eq!(empty.after_end(), None);
        }
        assert_eq!(empty.remove(ItemId(1)), Removed::Nothing);
        empty.append(items(0..2));
        assert_eq!(current(&empty), Some(0));
    }

    #[test]
    fn previous_wraps_only_when_repeating() {
        let mut queue = queue(3, 1);
        assert!(queue.skip_previous());
        assert!(!queue.skip_previous());
        queue.set_repeat(Repeat::All);
        assert!(queue.skip_previous());
        assert_eq!(current(&queue), Some(2));
    }

    #[test]
    fn edits_keep_the_current_item() {
        let mut queue = queue(4, 2);
        queue.insert_next(items(10..12));
        assert_eq!(ids(&queue), [0, 1, 2, 10, 11, 3]);
        queue.move_to(ItemId(2), 0);
        assert_eq!((ids(&queue), current(&queue)), (vec![2, 0, 1, 10, 11, 3], Some(2)));
        queue.move_to(ItemId(2), 99);
        assert_eq!((ids(&queue), current(&queue)), (vec![0, 1, 10, 11, 3, 2], Some(2)));
        assert_eq!(queue.remove(ItemId(0)), Removed::Other);
        assert_eq!(current(&queue), Some(2));
    }

    #[test]
    fn removing_the_current_item_moves_on() {
        let mut queue = queue(3, 1);
        assert_eq!(queue.remove(ItemId(1)), Removed::Current);
        assert_eq!(current(&queue), Some(2));
        assert_eq!(queue.remove(ItemId(2)), Removed::LastPlaying);
        assert_eq!(current(&queue), Some(0));
        assert_eq!(queue.remove(ItemId(0)), Removed::LastPlaying);
        assert_eq!(current(&queue), None);
    }

    #[test]
    fn shuffle_plays_everything_once_and_can_be_undone() {
        let mut queue = queue(50, 7);
        queue.set_shuffle(true);
        assert_eq!(current(&queue), Some(7));
        let mut played = play(&mut queue, 100);
        assert_eq!(played.len(), 49);
        played.push(7);
        played.sort();
        assert_eq!(played, (0..50).collect::<Vec<_>>());

        queue.insert_next(items(60..61));
        queue.append(items(70..71));
        let at = current(&queue);
        queue.set_shuffle(false);
        assert_eq!(current(&queue), at);
        let restored: Vec<_> = ids(&queue).into_iter().filter(|&id| id < 50).collect();
        assert_eq!(restored, (0..50).collect::<Vec<_>>());
        assert_eq!(ids(&queue).last(), Some(&70));
    }

    #[test]
    fn autoplay_continues_after_the_users_own_items() {
        let mut queue = queue(2, 0);
        queue.add_autoplay(items(10..14));
        assert_eq!(queue.own(), 2);
        queue.append(items(2..3));
        queue.insert_next(items(3..4));
        assert_eq!((ids(&queue), queue.own()), (vec![0, 3, 1, 2, 10, 11, 12, 13], 4));
        // Own items stay in front.
        queue.move_to(ItemId(0), 6);
        assert_eq!((ids(&queue), queue.own()), (vec![3, 1, 2, 0, 10, 11, 12, 13], 4));
        assert_eq!(current(&queue), Some(0));
        assert_eq!(play(&mut queue, 1), [10]);
        assert_eq!(queue.own(), 5);
        queue.keep(ItemId(13));
        assert_eq!((ids(&queue), queue.own()), (vec![3, 1, 2, 0, 10, 13, 11, 12], 6));
        assert_eq!(queue.remove(ItemId(11)), Removed::Other);
        assert_eq!(queue.own(), 6);
        queue.move_to(ItemId(12), 0);
        assert_eq!((ids(&queue), queue.own(), current(&queue)), (vec![12, 3, 1, 2, 0, 10, 13], 7, Some(10)));
    }

    #[test]
    fn what_autoplay_adds_is_not_shuffled_and_not_repeated() {
        let mut queue = queue(5, 1);
        queue.add_autoplay(items(10..15));
        queue.set_shuffle(true);
        assert_eq!(ids(&queue)[5..], [10, 11, 12, 13, 14]);
        // Skips two, which then count as played.
        queue.select(ItemId(12));
        assert_eq!(queue.own(), 8);
        let mut restored = Queue::default();
        restored.restore(queue.snapshot());
        assert_eq!((ids(&restored), restored.own(), current(&restored)), (ids(&queue), 8, Some(12)));
        queue.set_shuffle(false);
        assert_eq!(ids(&queue), [0, 1, 2, 3, 4, 10, 11, 12, 13, 14]);
        queue.set_repeat(Repeat::All);
        assert_eq!(play(&mut queue, 1), [0]);
        queue.add_autoplay(items(20..22));
        assert_eq!((queue.items().len(), queue.own()), (8, 8));
    }

    #[test]
    fn removing_the_last_own_item_goes_on_with_autoplay() {
        let mut queue = queue(1, 0);
        queue.add_autoplay(items(10..12));
        assert_eq!(queue.remove(ItemId(0)), Removed::Current);
        assert_eq!((current(&queue), queue.own()), (Some(10), 1));
    }

    #[test]
    fn a_restored_queue_plays_and_unshuffles_like_the_original() {
        let mut original = queue(9, 4);
        let mut plain = Queue::default();
        plain.restore(original.snapshot());
        assert_eq!((ids(&plain), current(&plain)), (ids(&original), Some(4)));

        original.set_shuffle(true);
        original.skip_next();
        original.insert_next(items(20..22));
        let mut restored = Queue::default();
        restored.restore(original.snapshot());
        for shuffled in [true, false] {
            assert_eq!(restored.shuffled(), shuffled);
            assert_eq!((ids(&restored), current(&restored)), (ids(&original), current(&original)));
            restored.set_shuffle(false);
            original.set_shuffle(false);
        }
    }

    #[test]
    fn a_damaged_snapshot_still_gives_a_working_queue() {
        for shuffle in [vec![], vec![0, 0, 1], vec![0, 1, 7]] {
            let mut queue = queue(1, 0);
            queue.restore(Snapshot {
                items: items(0..3),
                shuffle: Some(shuffle),
                current: Some(9),
                ..Default::default()
            });
            assert_eq!((ids(&queue), current(&queue)), (vec![0, 1, 2], Some(0)));
            assert!(!queue.shuffled());
        }
        let mut empty = queue(2, 1);
        empty.restore(Snapshot::default());
        assert_eq!(current(&empty), None);
    }

    #[test]
    fn shuffled_repeat_reshuffles_without_playing_a_song_twice_in_a_row() {
        for _ in 0..50 {
            let mut queue = queue(4, 0);
            queue.set_repeat(Repeat::All);
            queue.set_shuffle(true);
            let played = play(&mut queue, 40);
            assert!(played.windows(2).all(|pair| pair[0] != pair[1]), "{played:?}");
            for round in played[3..].chunks_exact(4) {
                let mut round = round.to_vec();
                round.sort();
                assert_eq!(round, [0, 1, 2, 3]);
            }
        }
    }
}
