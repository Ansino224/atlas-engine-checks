//! A Fenwick tree of non-negative whole numbers: prefix sums and a search by sum in O(log n).
//! The lists keep their row extents here in 1/64 of a logical pixel, so sums are exact and
//! identical on every run.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fenwick {
    /// 1-based: `tree[i]` holds the sum of the `i & -i` values that end at `i`.
    tree: Vec<i64>,
}

impl Fenwick {
    /// Builds the tree from the values in O(n).
    pub(crate) fn build(values: &[i64]) -> Self {
        let n = values.len();
        let mut tree = vec![0; n + 1];
        tree[1..].copy_from_slice(values);
        for i in 1..=n {
            let j = i + (i & i.wrapping_neg());
            if j <= n {
                tree[j] += tree[i];
            }
        }
        Self { tree }
    }

    fn len(&self) -> usize {
        self.tree.len().saturating_sub(1)
    }

    /// Adds `delta` to the value at `index` (0-based).
    pub(crate) fn add(&mut self, index: usize, delta: i64) {
        let n = self.len();
        let mut i = index + 1;
        while i <= n {
            self.tree[i] += delta;
            i += i & i.wrapping_neg();
        }
    }

    /// The sum of the first `count` values.
    pub(crate) fn prefix(&self, count: usize) -> i64 {
        let mut i = count.min(self.len());
        let mut sum = 0;
        while i > 0 {
            sum += self.tree[i];
            i -= i & i.wrapping_neg();
        }
        sum
    }

    /// The largest `count` whose prefix sum is at most `target` (values must be positive).
    pub(crate) fn find_at_most(&self, target: i64) -> usize {
        let n = self.len();
        if target < 0 || n == 0 {
            return 0;
        }
        let mut pos = 0;
        let mut rest = target;
        let mut step = 1usize << (usize::BITS - 1 - n.leading_zeros());
        while step > 0 {
            let next = pos + step;
            if next <= n && self.tree[next] <= rest {
                pos = next;
                rest -= self.tree[next];
            }
            step >>= 1;
        }
        pos
    }
}

#[cfg(test)]
mod tests {
    use super::Fenwick;

    #[test]
    fn prefix_and_search_match_a_scan() {
        let values: Vec<i64> = (0..37).map(|i| 1 + (i * 7) % 13).collect();
        let mut fen = Fenwick::build(&values);
        let mut values = values;
        values[5] += 40;
        fen.add(5, 40);
        let mut sum = 0;
        for (count, _) in values.iter().enumerate() {
            assert_eq!(fen.prefix(count), sum);
            assert_eq!(fen.find_at_most(sum), count);
            sum += values[count];
        }
        assert_eq!(fen.prefix(values.len()), sum);
        assert_eq!(fen.find_at_most(sum + 5), values.len());
        assert_eq!(fen.find_at_most(-1), 0);
        assert_eq!(Fenwick::default().find_at_most(5), 0);
    }
}
