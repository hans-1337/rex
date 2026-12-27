// SPDX-License-Identifier: GPL-3.0-only

//! How the parts of a tab are arranged: a tree where every branch is split into
//! two halves.

use rusty_ui::canvas::Rect;

/// Between two parts.
pub const GAP: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Tree {
    Part(usize),
    Split {
        /// Next to each other, or below each other.
        side_by_side: bool,
        /// How much the first one gets, from 0.0 to 1.0.
        share: f32,
        halves: Box<[Tree; 2]>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

impl Tree {
    /// Puts a new part next to another one.
    pub fn split(&mut self, at: usize, new: usize, side_by_side: bool) {
        match self {
            Tree::Part(part) if *part == at => {
                *self = Tree::Split {
                    side_by_side,
                    share: 0.5,
                    halves: Box::new([Tree::Part(at), Tree::Part(new)]),
                };
            }
            Tree::Part(_) => {}
            Tree::Split { halves, .. } => {
                for half in halves.iter_mut() {
                    half.split(at, new, side_by_side);
                }
            }
        }
    }

    /// Takes a part away, the other half gets its space. False if nothing is
    /// left.
    pub fn remove(&mut self, gone: usize) -> bool {
        match self {
            Tree::Part(part) => *part != gone,
            Tree::Split { halves, .. } => {
                let [first, second] = halves.as_mut();
                match (first.remove(gone), second.remove(gone)) {
                    (true, true) => {}
                    (true, false) => *self = first.clone(),
                    (false, true) => *self = second.clone(),
                    (false, false) => return false,
                }
                true
            }
        }
    }

    pub fn parts(&self) -> Vec<usize> {
        match self {
            Tree::Part(part) => vec![*part],
            Tree::Split { halves, .. } => halves.iter().flat_map(Tree::parts).collect(),
        }
    }

    /// Where every part is.
    pub fn places(&self, area: Rect) -> Vec<(usize, Rect)> {
        match self {
            Tree::Part(part) => vec![(*part, area)],
            Tree::Split { halves, .. } => {
                let (first, second, _) = self.cut(area);
                let mut places = halves[0].places(first);
                places.extend(halves[1].places(second));
                places
            }
        }
    }

    /// The two halves and the gap between them.
    fn cut(&self, area: Rect) -> (Rect, Rect, Rect) {
        let Tree::Split {
            side_by_side,
            share,
            ..
        } = self
        else {
            return (area, area, Rect::default());
        };
        if *side_by_side {
            let left = ((area.w - GAP) * share).round();
            let gap = Rect::new(area.x + left, area.y, GAP, area.h);
            let right = Rect::new(gap.right(), area.y, area.w - left - GAP, area.h);
            (Rect { w: left, ..area }, right, gap)
        } else {
            let top = ((area.h - GAP) * share).round();
            let gap = Rect::new(area.x, area.y + top, area.w, GAP);
            let below = Rect::new(area.x, gap.bottom(), area.w, area.h - top - GAP);
            (Rect { h: top, ..area }, below, gap)
        }
    }

    /// The gaps, which can be moved with the mouse. `each` gets the gap, the
    /// whole area of that split, and its share.
    pub fn gaps(&mut self, area: Rect, each: &mut impl FnMut(Rect, Rect, bool, &mut f32)) {
        let (first, second, gap) = self.cut(area);
        if let Tree::Split {
            side_by_side,
            share,
            halves,
        } = self
        {
            each(gap, area, *side_by_side, share);
            halves[0].gaps(first, each);
            halves[1].gaps(second, each);
        }
    }

    /// The next part in a direction.
    pub fn next(&self, area: Rect, from: usize, way: Way) -> Option<usize> {
        let places = self.places(area);
        let (_, here) = places.iter().find(|(part, _)| *part == from)?;
        let (x, y) = here.middle();
        let distance = |there: &Rect| {
            let (to_x, to_y) = there.middle();
            let overlaps = match way {
                Way::Left | Way::Right => there.y < here.bottom() && there.bottom() > here.y,
                Way::Up | Way::Down => there.x < here.right() && there.right() > here.x,
            };
            let far = match way {
                Way::Left => here.x - there.right(),
                Way::Right => there.x - here.right(),
                Way::Up => here.y - there.bottom(),
                Way::Down => there.y - here.bottom(),
            };
            let aside = match way {
                Way::Left | Way::Right => (to_y - y).abs(),
                Way::Up | Way::Down => (to_x - x).abs(),
            };
            (overlaps && far >= 0.0).then_some(far * 100.0 + aside)
        };
        let near = places.iter().filter(|(part, _)| *part != from);
        near.filter_map(|(part, there)| Some((*part, distance(there)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(part, _)| part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitting() {
        let area = Rect::new(0.0, 0.0, 204.0, 104.0);
        let mut tree = Tree::Part(1);
        tree.split(1, 2, true);
        tree.split(2, 3, false);
        assert_eq!(tree.parts(), [1, 2, 3]);
        let places = tree.places(area);
        assert_eq!(places[0].1, Rect::new(0.0, 0.0, 100.0, 104.0));
        assert_eq!(places[2].1, Rect::new(104.0, 54.0, 100.0, 50.0));

        assert_eq!(tree.next(area, 1, Way::Right), Some(2));
        assert_eq!(tree.next(area, 2, Way::Down), Some(3));
        assert_eq!(tree.next(area, 3, Way::Left), Some(1));
        assert_eq!(tree.next(area, 1, Way::Left), None);

        assert!(tree.remove(2));
        assert_eq!(tree.places(area)[1].1, Rect::new(104.0, 0.0, 100.0, 104.0));
        assert!(tree.remove(1));
        assert_eq!(tree, Tree::Part(3));
        assert!(!tree.remove(3));
    }

    #[test]
    fn moving_a_gap() {
        let area = Rect::new(0.0, 0.0, 204.0, 104.0);
        let mut tree = Tree::Part(1);
        tree.split(1, 2, true);
        let mut count = 0;
        tree.gaps(area, &mut |gap, whole, side_by_side, share| {
            assert!(gap.x == 100.0 && whole == area && side_by_side);
            *share = 0.25;
            count += 1;
        });
        assert_eq!(count, 1);
        assert_eq!(tree.places(area)[0].1.w, 50.0);
    }
}
