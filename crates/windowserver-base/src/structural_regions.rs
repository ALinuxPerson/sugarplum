//! The hit-test and tracking areas that clients added to windows, and the ids that connections reserved for them.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use sugarplum_models::{
    ConnectionId, ContextId, EventMask, StructuralRegionId, StructuralRegionType, WindowId,
    WindowLocal,
};
use sugarplum_skylight_protocol::formats::region::Region;

use crate::limits::{MAX_RESERVED_STRUCTURAL_IDS, MAX_STRUCTURAL_REGIONS_PER_CONNECTION};

/// A structural region (a hit-test or tracking area) a client added to one of its windows. Stored for the events
/// increment; nothing routes events from them yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralRegion {
    /// The connection that added it.
    pub owner: ConnectionId,
    /// The window.
    pub wid: WindowId,
    /// The region it goes inside, 0 for none. It is not followed: that one may be gone.
    pub parent: StructuralRegionId,
    /// The layer context it belongs to, 0 for none.
    pub layer_context: ContextId,
    /// What it is for. No region of a type that does not exist is added.
    pub kind: StructuralRegionType,
    /// The shape in window coordinates.
    pub shape: Region<WindowLocal>,
    /// `StructuralRegionSetEventMask`.
    pub event_mask: EventMask,
    /// `StructuralRegionSetClippedByWindow`: the window id, 0 for none.
    pub clipped_by: WindowId,
    /// `TrackingRegionSetIsEnabled`.
    pub enabled: bool,
}

/// Why a connection gets no range of ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ReserveError {
    /// There are not that many ids left.
    #[error("not enough structural region ids are left")]
    Exhausted,
    /// The connection would have more than [`MAX_RESERVED_STRUCTURAL_IDS`].
    #[error(
        "the connection would reserve more than {MAX_RESERVED_STRUCTURAL_IDS} structural region ids"
    )]
    Limit,
}

/// Why a connection may not add a region with an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum IdError {
    /// It is in no range that the connection reserved.
    #[error("the connection did not reserve the structural region id")]
    NotReserved,
    /// The connection has used it before.
    #[error("the structural region id was used before")]
    Used,
}

/// The ids of one connection. No more can be used than are reserved, so [`MAX_RESERVED_STRUCTURAL_IDS`] limits both.
#[derive(Default)]
struct ReservedIds {
    ranges: Vec<Range<StructuralRegionId>>,
    used: BTreeSet<StructuralRegionId>,
}

/// The structural regions that clients added, and the ids they reserved for them.
pub(crate) struct StructuralRegions {
    regions: BTreeMap<StructuralRegionId, StructuralRegion>,
    /// The ids each connection reserved. No two ranges overlap, so an id names one connection's region.
    reserved: BTreeMap<ConnectionId, ReservedIds>,
    /// The first id of the next range. It never goes back, so no id is given out twice.
    next_id: StructuralRegionId,
}

impl Default for StructuralRegions {
    fn default() -> Self {
        Self {
            regions: BTreeMap::new(),
            reserved: BTreeMap::new(),
            next_id: StructuralRegionId(1),
        }
    }
}

impl StructuralRegions {
    /// Reserve `count` ids for a connection, or one for a count of 0. Returns the first.
    ///
    /// # Errors
    ///
    /// Returns [`ReserveError`], and takes no ids, if too few are left or the connection would have too many.
    pub fn reserve(
        &mut self,
        client: ConnectionId,
        count: u32,
    ) -> Result<StructuralRegionId, ReserveError> {
        let count = u64::from(count.max(1));
        let first = self.next_id;
        let end = first.0.checked_add(count).ok_or(ReserveError::Exhausted)?;
        let end = StructuralRegionId(end);
        let held = self.reserved.get(&client).into_iter();
        let held = held.flat_map(|ids| &ids.ranges);
        let held: u64 = held.map(|range| range.end.0 - range.start.0).sum();
        if held.saturating_add(count) > MAX_RESERVED_STRUCTURAL_IDS {
            return Err(ReserveError::Limit);
        }
        let ids = self.reserved.entry(client).or_default();
        ids.ranges.push(first..end);
        self.next_id = end;
        Ok(first)
    }

    /// Use up an id for a region of this connection, whether the region is added in the end or not.
    ///
    /// # Errors
    ///
    /// Returns [`IdError`] if the connection did not reserve the id or has used it before.
    pub fn use_id(&mut self, client: ConnectionId, id: StructuralRegionId) -> Result<(), IdError> {
        let ids = self.reserved.get_mut(&client).ok_or(IdError::NotReserved)?;
        if !ids.ranges.iter().any(|range| range.contains(&id)) {
            return Err(IdError::NotReserved);
        }
        if ids.used.insert(id) {
            Ok(())
        } else {
            Err(IdError::Used)
        }
    }

    /// Add a region. The caller has [used up](Self::use_id) the id for it.
    ///
    /// # Errors
    ///
    /// Returns how many regions the owner has, and changes nothing, if it may have no more.
    pub fn insert(
        &mut self,
        id: StructuralRegionId,
        region: StructuralRegion,
    ) -> Result<(), usize> {
        let own = self
            .regions
            .values()
            .filter(|other| other.owner == region.owner);
        let held = own.count();
        if held >= MAX_STRUCTURAL_REGIONS_PER_CONNECTION {
            return Err(held);
        }
        self.regions.insert(id, region);
        Ok(())
    }

    /// The region with this id, whichever connection added it.
    pub fn get(&self, id: StructuralRegionId) -> Option<&StructuralRegion> {
        self.regions.get(&id)
    }

    /// The region with this id, if this connection added it, to change anything but its owner and window.
    pub fn owned_mut(
        &mut self,
        client: ConnectionId,
        id: StructuralRegionId,
    ) -> Option<&mut StructuralRegion> {
        self.regions
            .get_mut(&id)
            .filter(|region| region.owner == client)
    }

    /// Remove a region that this connection added. Any other stays.
    pub fn remove(&mut self, client: ConnectionId, id: StructuralRegionId) {
        if self.owned_mut(client, id).is_some() {
            self.regions.remove(&id);
        }
    }

    /// Every region, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (StructuralRegionId, &StructuralRegion)> {
        self.regions.iter().map(|(&id, region)| (id, region))
    }

    /// Drop the regions of a connection that closed, and the ranges it reserved.
    pub fn forget_connection(&mut self, client: ConnectionId) {
        self.regions.retain(|_, region| region.owner != client);
        self.reserved.remove(&client);
    }

    /// Drop the regions of a window that is gone. Their ids stay used.
    pub fn forget_window(&mut self, wid: WindowId) {
        self.regions.retain(|_, region| region.wid != wid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: ConnectionId = ConnectionId(1);
    const B: ConnectionId = ConnectionId(2);
    const WINDOW: WindowId = WindowId(100);
    const MOST_IDS: u32 = MAX_RESERVED_STRUCTURAL_IDS as u32;

    fn region(owner: ConnectionId, wid: WindowId) -> StructuralRegion {
        StructuralRegion {
            owner,
            wid,
            parent: StructuralRegionId::NONE,
            layer_context: ContextId::NONE,
            kind: StructuralRegionType::Tracking,
            shape: Region::default(),
            event_mask: EventMask::empty(),
            clipped_by: WindowId::NONE,
            enabled: false,
        }
    }

    fn ids(regions: &StructuralRegions) -> Vec<u64> {
        regions.iter().map(|(id, _)| id.0).collect()
    }

    #[test]
    fn no_id_is_given_out_twice() {
        let mut regions = StructuralRegions::default();
        let mut reserve = |client, count| regions.reserve(client, count).map(|first| first.0);
        assert_eq!(reserve(A, 10), Ok(1));
        assert_eq!(reserve(B, 5), Ok(11));
        // A count of 0 is one id.
        assert_eq!(reserve(A, 0), Ok(16));
        assert_eq!(reserve(A, 1), Ok(17));
        regions.forget_connection(A);
        regions.forget_connection(B);
        assert_eq!(regions.reserve(A, 1), Ok(StructuralRegionId(18)));
    }

    #[test]
    fn a_reserved_id_is_its_connections_from_the_first_to_the_last_of_a_range() {
        let mut regions = StructuralRegions::default();
        for (client, count) in [(A, 3), (B, 2), (A, 1)] {
            assert!(regions.reserve(client, count).is_ok());
        }
        let mut used = |client| {
            let used = (0..8).filter(|&id| regions.use_id(client, StructuralRegionId(id)).is_ok());
            used.collect::<Vec<_>>()
        };
        assert_eq!(used(A), [1, 2, 3, 6]);
        assert_eq!(used(B), [4, 5]);
    }

    #[test]
    fn an_id_is_used_once_whatever_becomes_of_its_region() {
        let mut regions = StructuralRegions::default();
        assert_eq!(regions.reserve(A, 2), Ok(StructuralRegionId(1)));
        let (first, second) = (StructuralRegionId(1), StructuralRegionId(2));
        assert_eq!(regions.use_id(B, first), Err(IdError::NotReserved));
        assert_eq!(regions.use_id(A, first), Ok(()));
        assert_eq!(regions.use_id(A, first), Err(IdError::Used));
        assert_eq!(regions.insert(first, region(A, WINDOW)), Ok(()));
        regions.remove(A, first);
        assert_eq!(regions.use_id(A, first), Err(IdError::Used));
        assert_eq!(regions.use_id(A, second), Ok(()));
        regions.forget_window(WINDOW);
        assert_eq!(regions.use_id(A, second), Err(IdError::Used));
        // Nothing of it is left once the connection closes.
        regions.forget_connection(A);
        assert!(regions.reserved.is_empty());
    }

    #[test]
    fn a_connection_reserves_up_to_the_limit_in_all_its_ranges_together() {
        let mut regions = StructuralRegions::default();
        assert_eq!(regions.reserve(B, MOST_IDS + 1), Err(ReserveError::Limit));
        assert!(!regions.reserved.contains_key(&B), "nothing is kept for it");
        // The refused request took no ids.
        assert_eq!(regions.reserve(A, 10), Ok(StructuralRegionId(1)));
        assert_eq!(regions.reserve(A, MOST_IDS - 9), Err(ReserveError::Limit));
        assert_eq!(
            regions.reserve(A, MOST_IDS - 10),
            Ok(StructuralRegionId(11))
        );
        assert_eq!(regions.reserve(A, 0), Err(ReserveError::Limit));
        let next = StructuralRegionId(u64::from(MOST_IDS) + 1);
        assert_eq!(regions.reserve(B, MOST_IDS), Ok(next));
    }

    #[test]
    fn too_few_ids_left_is_found_before_the_limit() {
        let mut regions = StructuralRegions::default();
        assert!(regions.reserve(A, MOST_IDS).is_ok());
        regions.next_id = StructuralRegionId(u64::MAX - 5);
        assert_eq!(regions.reserve(A, 6), Err(ReserveError::Exhausted));
        assert_eq!(regions.reserve(A, 5), Err(ReserveError::Limit));
        assert_eq!(regions.reserve(B, 6), Err(ReserveError::Exhausted));
        assert_eq!(regions.reserve(B, 5), Ok(StructuralRegionId(u64::MAX - 5)));
    }

    #[test]
    fn a_connection_at_the_limit_adds_no_regions() {
        let mut regions = StructuralRegions::default();
        let most = MAX_STRUCTURAL_REGIONS_PER_CONNECTION as u64;
        for id in 1..=most {
            assert_eq!(
                regions.insert(StructuralRegionId(id), region(A, WINDOW)),
                Ok(())
            );
        }
        let new = StructuralRegionId(most + 1);
        let held = MAX_STRUCTURAL_REGIONS_PER_CONNECTION;
        assert_eq!(regions.insert(new, region(A, WINDOW)), Err(held));
        assert_eq!(regions.get(new), None);
        assert_eq!(regions.iter().count(), held);
        // The limit is each connection's own.
        assert_eq!(regions.insert(new, region(B, WINDOW)), Ok(()));
    }

    #[test]
    fn only_its_owner_changes_or_removes_a_region() {
        let mut regions = StructuralRegions::default();
        let id = StructuralRegionId(1);
        assert_eq!(regions.insert(id, region(A, WINDOW)), Ok(()));
        assert!(regions.owned_mut(B, id).is_none());
        regions.remove(B, id);
        regions.remove(A, StructuralRegionId(2));
        assert_eq!(ids(&regions), [1]);
        regions.owned_mut(A, id).expect("its own").enabled = true;
        assert!(regions.get(id).is_some_and(|region| region.enabled));
        regions.remove(A, id);
        assert!(ids(&regions).is_empty());
    }

    /// Ids 1 and 2 are `A`'s and 3 and 4 `B`'s, each with a region of `WINDOW` and one of another window.
    fn two_connections() -> StructuralRegions {
        let mut regions = StructuralRegions::default();
        for (client, first) in [(A, 1), (B, 3)] {
            assert_eq!(regions.reserve(client, 2), Ok(StructuralRegionId(first)));
            for (id, wid) in [(first, WINDOW), (first + 1, WindowId(101))] {
                let id = StructuralRegionId(id);
                assert_eq!(regions.use_id(client, id), Ok(()));
                let added = regions.insert(id, region(client, wid));
                assert_eq!(added, Ok(()));
            }
        }
        regions
    }

    #[test]
    fn a_connection_that_closes_leaves_no_regions_or_ranges_and_others_keep_theirs() {
        let mut regions = two_connections();
        regions.forget_connection(A);
        assert_eq!(ids(&regions), [3, 4]);
        let gone = regions.use_id(A, StructuralRegionId(1));
        assert_eq!(gone, Err(IdError::NotReserved));
        let used = regions.use_id(B, StructuralRegionId(3));
        assert_eq!(used, Err(IdError::Used));
        assert_eq!(regions.reserved.len(), 1);
    }

    #[test]
    fn a_window_that_goes_takes_its_regions_and_their_ids_stay_used() {
        let mut regions = two_connections();
        regions.forget_window(WINDOW);
        assert_eq!(ids(&regions), [2, 4]);
        for (client, id) in [(A, 1), (B, 3)] {
            let used = regions.use_id(client, StructuralRegionId(id));
            assert_eq!(used, Err(IdError::Used));
        }
    }
}
