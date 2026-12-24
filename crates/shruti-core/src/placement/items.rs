//! The items on the page, with their owners, and the difference between two placements.

use std::collections::BTreeMap;

use crate::base::units::ItemId;
use crate::model::item::{Change, Item, Owner};

/// All items of one dictation, by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Items {
    items: BTreeMap<ItemId, Item>,
    next_id: ItemId,
}

impl Items {
    /// The item with this id.
    #[must_use]
    pub fn get(&self, id: ItemId) -> Option<&Item> {
        self.items.get(&id)
    }

    /// Every item, by id.
    pub fn iter(&self) -> impl Iterator<Item = &Item> {
        self.items.values()
    }

    /// The number of items.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// True when there is no item.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The id the next new item gets.
    #[must_use]
    pub fn next_id(&self) -> ItemId {
        self.next_id
    }

    /// Applies one change. Ids only grow, so a rebuilt dictation hands out the same ones.
    pub fn apply(&mut self, change: &Change) {
        match change {
            Change::Added(item) | Change::Replaced(item) => {
                self.next_id = ItemId(self.next_id.0.max(item.id.0.saturating_add(1)));
                let _previous = self.items.insert(item.id, item.clone());
            }
            Change::Removed(id) => {
                let _removed = self.items.remove(id);
            }
        }
    }

    /// Gives these items to the person.
    pub fn give_to_person(&mut self, ids: &[ItemId]) {
        for id in ids {
            if let Some(item) = self.items.get_mut(id) {
                item.owner = Owner::Person;
            }
        }
    }

    /// The changes from the engine's items now to `next`. The person's items never change.
    #[must_use]
    pub fn changes_to(&self, next: &[Item]) -> Vec<Change> {
        let incoming: BTreeMap<ItemId, &Item> = next.iter().map(|item| (item.id, item)).collect();
        let mut changes = Vec::new();
        for old in self
            .items
            .values()
            .filter(|item| item.owner == Owner::Engine)
        {
            match incoming.get(&old.id) {
                None => changes.push(Change::Removed(old.id)),
                Some(new) if *new != old => changes.push(Change::Replaced((*new).clone())),
                Some(_) => {}
            }
        }
        let added = incoming
            .values()
            .filter(|item| !self.items.contains_key(&item.id));
        changes.extend(added.map(|item| Change::Added((*item).clone())));
        changes
    }
}
