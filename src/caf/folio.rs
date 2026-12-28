//! The folios of one CAF: the range, the next one to hand out and the annulled ones.

use crate::error::DteError;

/// Most folios one range may hold when it is listed one by one.
pub const MAX_EXPANDABLE_FOLIOS: u32 = 10_000;

/// A single folio or a run of them, ends included.
///
/// Built from `5`, `(7, 9)` or `[7, 9]`; a pair given backwards is turned around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolioRange {
    /// First folio.
    pub from: u32,
    /// Last folio.
    pub to: u32,
}

impl From<u32> for FolioRange {
    /// A range of one folio.
    fn from(folio: u32) -> Self {
        Self {
            from: folio,
            to: folio,
        }
    }
}

impl From<(u32, u32)> for FolioRange {
    /// An ascending range between both folios.
    fn from((first, last): (u32, u32)) -> Self {
        Self {
            from: first.min(last),
            to: first.max(last),
        }
    }
}

impl From<[u32; 2]> for FolioRange {
    /// An ascending range between both folios.
    fn from([first, last]: [u32; 2]) -> Self {
        Self::from((first, last))
    }
}

impl FolioRange {
    /// Lists every folio of the ranges once, in the order they were given.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidFolios`] for a range of more than
    /// [`MAX_EXPANDABLE_FOLIOS`] folios.
    pub fn expand(ranges: &[Self]) -> Result<Vec<u32>, DteError> {
        let mut seen = std::collections::HashSet::new();
        let mut folios = Vec::new();

        for Self { from, to } in ranges.iter().copied() {
            if to - from >= MAX_EXPANDABLE_FOLIOS {
                return Err(DteError::InvalidFolios(format!(
                    "Folio range [{from}, {to}] is too large for flat expansion."
                )));
            }

            folios.extend((from..=to).filter(|folio| seen.insert(*folio)));
        }

        Ok(folios)
    }
}

/// The folio bookkeeping of a CAF.
///
/// The annulled ranges are kept sorted, and touching or overlapping ones are merged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folio {
    /// First folio of the range.
    pub from: u32,
    /// Last folio of the range.
    pub to: u32,
    /// Next folio to hand out.
    pub current: u32,
    annulled: Vec<FolioRange>,
}

impl Folio {
    /// Creates the folios of a range with some already annulled.
    #[must_use]
    pub fn new(from: u32, to: u32, current: u32, annulled: &[FolioRange]) -> Self {
        let mut folio = Self {
            from,
            to,
            current,
            annulled: Vec::new(),
        };
        folio.annul(annulled);
        folio
    }

    /// Returns the annulled ranges, ascending.
    #[must_use]
    pub fn annulled(&self) -> &[FolioRange] {
        &self.annulled
    }

    /// Annuls folios or ranges.
    pub fn annul(&mut self, ranges: &[FolioRange]) -> &mut Self {
        self.annulled.extend_from_slice(ranges);
        self.annulled.sort_by_key(|range| range.from);

        let mut merged: Vec<FolioRange> = Vec::with_capacity(self.annulled.len());

        for range in self.annulled.drain(..) {
            match merged.last_mut() {
                Some(last) if range.from <= last.to.saturating_add(1) => {
                    last.to = last.to.max(range.to);
                }
                _ => merged.push(range),
            }
        }

        self.annulled = merged;
        self
    }

    /// Annuls every folio that was not handed out yet.
    pub fn annul_all(&mut self) -> &mut Self {
        if self.current <= self.to {
            self.annul(&[FolioRange::from((self.current, self.to))]);
        }

        self
    }

    /// Takes folios or ranges back from the annulled ones, splitting ranges where needed.
    pub fn restore(&mut self, ranges: &[FolioRange]) -> &mut Self {
        for removed in ranges {
            let mut kept = Vec::with_capacity(self.annulled.len() + 1);

            for range in &self.annulled {
                if range.to < removed.from || range.from > removed.to {
                    kept.push(*range);
                    continue;
                }

                if range.from < removed.from {
                    kept.push(FolioRange {
                        from: range.from,
                        to: removed.from - 1,
                    });
                }

                if range.to > removed.to {
                    kept.push(FolioRange {
                        from: removed.to + 1,
                        to: range.to,
                    });
                }
            }

            self.annulled = kept;
        }

        self
    }

    /// Returns whether the folio is annulled.
    #[must_use]
    pub fn is_annulled(&self, folio: u32) -> bool {
        self.range_containing(folio).is_some()
    }

    /// Returns whether the folio is inside the CAF range.
    #[must_use]
    pub fn is_in_range(&self, folio: u32) -> bool {
        (self.from..=self.to).contains(&folio)
    }

    /// Returns whether the folio is in range and was not handed out yet.
    #[must_use]
    pub fn is_allocatable(&self, folio: u32) -> bool {
        folio >= self.current && self.is_in_range(folio)
    }

    /// Returns the next folio that would be handed out, if any.
    #[must_use]
    pub fn first(&self) -> Option<u32> {
        let mut folio = self.current;

        while folio <= self.to {
            match self.range_containing(folio) {
                Some(range) => folio = range.to.checked_add(1)?,
                None => return Some(folio),
            }
        }

        None
    }

    /// Returns the last folio that can still be handed out, if any.
    #[must_use]
    pub fn last(&self) -> Option<u32> {
        let mut folio = self.to;

        while folio >= self.current {
            match self.range_containing(folio) {
                Some(range) => folio = range.from.checked_sub(1)?,
                None => return Some(folio),
            }
        }

        None
    }

    /// Returns how many folios can still be handed out.
    #[must_use]
    pub fn remaining(&self) -> u32 {
        self.blocks()
            .iter()
            .map(|block| block.to - block.from + 1)
            .sum()
    }

    /// Returns whether no folio is left.
    #[must_use]
    pub fn is_exhausted(&self) -> bool {
        self.first().is_none()
    }

    /// Returns the runs of folios still available.
    #[must_use]
    pub fn blocks(&self) -> Vec<FolioRange> {
        let mut blocks = Vec::new();
        let mut from = self.current;

        for range in &self.annulled {
            if range.to < self.current || range.from > self.to {
                continue;
            }

            if from < range.from {
                blocks.push(FolioRange {
                    from,
                    to: range.from - 1,
                });
            }

            from = from.max(range.to.saturating_add(1));
        }

        if from <= self.to {
            blocks.push(FolioRange { from, to: self.to });
        }

        blocks
    }

    /// Hands out the next available folio and moves past it; `None` when depleted.
    pub fn take_next(&mut self) -> Option<u32> {
        let folio = self.first();

        self.current = match folio {
            Some(folio) => folio.saturating_add(1),
            None => self.current.max(self.to.saturating_add(1)),
        };
        folio
    }

    /// Returns the annulled range that holds the folio.
    fn range_containing(&self, folio: u32) -> Option<FolioRange> {
        // Sorted and disjoint, so the first range that does not end before it is the only candidate.
        let index = self.annulled.partition_point(|range| range.to < folio);

        self.annulled
            .get(index)
            .copied()
            .filter(|range| range.from <= folio)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranges(pairs: &[(u32, u32)]) -> Vec<FolioRange> {
        pairs.iter().copied().map(FolioRange::from).collect()
    }

    #[test]
    fn overlapping_and_adjacent_ranges_are_merged() {
        let folio = Folio::new(1, 100, 1, &ranges(&[(6, 10), (1, 5), (20, 25), (22, 30)]));

        assert_eq!(folio.annulled(), ranges(&[(1, 10), (20, 30)]));
    }

    #[test]
    fn restoring_splits_ranges() {
        let mut folio = Folio::new(1, 100, 1, &ranges(&[(1, 10)]));
        folio.restore(&[5.into()]);
        assert_eq!(folio.annulled(), ranges(&[(1, 4), (6, 10)]));

        folio.restore(&[(3, 8).into()]);
        assert_eq!(folio.annulled(), ranges(&[(1, 2), (9, 10)]));
    }

    #[test]
    fn available_blocks_first_last_and_remaining_skip_annulled_folios() {
        let folio = Folio::new(1, 10, 1, &ranges(&[(3, 4), (8, 8)]));

        assert_eq!(folio.blocks(), ranges(&[(1, 2), (5, 7), (9, 10)]));
        assert_eq!(folio.remaining(), 7);

        let folio = Folio::new(1, 10, 1, &ranges(&[(1, 2), (10, 10)]));
        assert_eq!((folio.first(), folio.last()), (Some(3), Some(9)));
    }

    #[test]
    fn allocatable_folios_are_taken_in_order_until_depleted() {
        let mut folio = Folio::new(1, 5, 1, &ranges(&[(2, 4)]));

        assert_eq!(folio.take_next(), Some(1));
        assert!(!folio.is_allocatable(1));
        assert_eq!(folio.take_next(), Some(5));
        assert_eq!(folio.take_next(), None);
        assert_eq!(folio.current, 6);
        assert!(folio.is_exhausted());
        assert_eq!(folio.remaining(), 0);
    }

    #[test]
    fn annul_all_covers_only_the_unused_folios() {
        let mut folio = Folio::new(1, 10, 5, &[]);
        folio.annul_all();

        assert_eq!(folio.annulled(), ranges(&[(5, 10)]));
        assert_eq!(folio.last(), None);
    }

    #[test]
    fn expanding_lists_each_folio_once_and_refuses_huge_ranges() {
        assert_eq!(
            FolioRange::expand(&[4.into(), 5.into(), (9, 7).into(), 8.into()]),
            Ok(vec![4, 5, 7, 8, 9])
        );
        assert!(FolioRange::expand(&[(1, MAX_EXPANDABLE_FOLIOS + 1).into()]).is_err());
        assert!(FolioRange::expand(&[(1, MAX_EXPANDABLE_FOLIOS).into()]).is_ok());
    }
}
