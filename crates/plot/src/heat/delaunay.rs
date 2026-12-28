//! Delaunay triangulation of points on an integer grid, so that both tests it rests on are
//! exact: the points are sorted and added one after another outside the hull so far, and edges
//! are flipped until no point lies inside another triangle's circle.

/// The largest coordinate [`triangulate`] takes; the circle test then fits in an `i128`.
pub(super) const SIDE: i64 = 1 << 30;

const NONE: usize = usize::MAX;

struct Mesh<'a> {
    at: &'a [(i64, i64)],
    /// Three corners per triangle, turning the positive way.
    corners: Vec<usize>,
    /// The half edge on the other side of each half edge, [`NONE`] on the hull.
    twin: Vec<usize>,
    /// The hull: the vertex after and before each hull vertex, and the half edge from a vertex
    /// to the one after it.
    next: Vec<usize>,
    prev: Vec<usize>,
    edge: Vec<usize>,
}

fn turn(a: (i64, i64), b: (i64, i64), c: (i64, i64)) -> i128 {
    i128::from(b.0 - a.0) * i128::from(c.1 - a.1) - i128::from(b.1 - a.1) * i128::from(c.0 - a.0)
}

/// Whether `d` lies inside the circle through `a`, `b`, `c`, which turn the positive way.
fn in_circle(a: (i64, i64), b: (i64, i64), c: (i64, i64), d: (i64, i64)) -> bool {
    let rel = |p: (i64, i64)| {
        let (x, y) = (i128::from(p.0 - d.0), i128::from(p.1 - d.1));
        (x, y, x * x + y * y)
    };
    let (a, b, c) = (rel(a), rel(b), rel(c));
    a.2 * (b.0 * c.1 - c.0 * b.1) - b.2 * (a.0 * c.1 - c.0 * a.1) + c.2 * (a.0 * b.1 - b.0 * a.1)
        > 0
}

fn after(e: usize) -> usize {
    if e % 3 == 2 { e - 2 } else { e + 1 }
}

impl Mesh<'_> {
    fn link(&mut self, e: usize, other: usize) {
        self.twin[e] = other;
        if other != NONE {
            self.twin[other] = e;
        } else {
            self.edge[self.corners[e]] = e;
        }
    }

    /// Adds the triangle `a b c` whose edges `ab`, `bc`, `ca` face the given half edges.
    fn add(&mut self, a: usize, b: usize, c: usize, facing: [usize; 3]) -> usize {
        let t = self.corners.len();
        self.corners.extend([a, b, c]);
        self.twin.extend([NONE; 3]);
        for (k, other) in facing.into_iter().enumerate() {
            self.link(t + k, other);
        }
        t
    }

    /// Flips edges, starting with `e`, until the circle test holds around them.
    fn legalize(&mut self, e: usize, todo: &mut Vec<usize>) {
        todo.clear();
        todo.push(e);
        while let Some(a) = todo.pop() {
            let b = self.twin[a];
            if b == NONE {
                continue;
            }
            let (a1, a2) = (after(a), after(after(a)));
            let (b1, b2) = (after(b), after(after(b)));
            // The triangles p q r and q p s share the edge p q.
            let (p, q) = (self.corners[a], self.corners[a1]);
            let (r, s) = (self.corners[a2], self.corners[b2]);
            if !in_circle(self.at[p], self.at[q], self.at[r], self.at[s]) {
                continue;
            }
            // They become s r p (where p q r was) and r s q.
            let (qr, rp) = (self.twin[a1], self.twin[a2]);
            let (ps, sq) = (self.twin[b1], self.twin[b2]);
            (self.corners[a], self.corners[a1], self.corners[a2]) = (s, r, p);
            (self.corners[b], self.corners[b1], self.corners[b2]) = (r, s, q);
            self.link(a, b);
            self.link(a1, rp);
            self.link(a2, ps);
            self.link(b1, sq);
            self.link(b2, qr);
            todo.extend([a2, a1, b1, b2]);
        }
    }
}

/// The triangles over `points`, three indices each. Points must be distinct, within
/// `0..=`[`SIDE`] and sorted by x, then y. Empty when they all lie on one line.
pub(super) fn triangulate(at: &[(i64, i64)]) -> Vec<usize> {
    let n = at.len();
    // The first point off the line of the first two.
    let Some(k) = (2..n).find(|&k| turn(at[0], at[1], at[k]) != 0) else {
        return Vec::new();
    };
    let mut m = Mesh {
        at,
        corners: Vec::with_capacity(6 * n),
        twin: Vec::with_capacity(6 * n),
        next: vec![NONE; n],
        prev: vec![NONE; n],
        edge: vec![NONE; n],
    };
    // A fan from point k over the points on the line before it.
    let left = turn(at[0], at[1], at[k]) > 0;
    let mut last = NONE;
    for i in 0..k - 1 {
        let (a, b) = if left { (i, i + 1) } else { (i + 1, i) };
        // Edge b-k of one triangle is edge k-a of the next when the line runs on.
        let (shared_bk, shared_ka) = match (last, left) {
            (NONE, _) => (NONE, NONE),
            (t, true) => (NONE, t + 1),
            (t, false) => (t + 2, NONE),
        };
        last = m.add(a, b, k, [NONE, shared_bk, shared_ka]);
    }
    let ring: Vec<usize> = if left {
        (0..=k).collect()
    } else {
        std::iter::once(0).chain((1..=k).rev()).collect()
    };
    for (i, &v) in ring.iter().enumerate() {
        let w = ring[(i + 1) % ring.len()];
        m.next[v] = w;
        m.prev[w] = v;
    }
    for e in 0..m.corners.len() {
        if m.twin[e] == NONE {
            m.edge[m.corners[e]] = e;
        }
    }
    let mut todo = Vec::new();
    for e in 0..m.corners.len() {
        m.legalize(e, &mut todo);
    }
    for p in k + 1..n {
        // The point before is the rightmost, so it is on the hull and sees p's side. An edge
        // v -> next(v) is visible when p lies on its outer side.
        let seen = |m: &Mesh<'_>, v: usize| turn(at[v], at[m.next[v]], at[p]) < 0;
        let mut from = p - 1;
        while seen(&m, m.prev[from]) {
            from = m.prev[from];
        }
        while !seen(&m, from) {
            from = m.next[from];
        }
        let mut v = from;
        let mut new = Vec::new();
        let mut side = NONE;
        while seen(&m, v) {
            let w = m.next[v];
            let old = m.edge[v];
            // v p w turns the positive way; w v faces the old hull edge v w.
            let t = m.add(w, v, p, [old, NONE, NONE]);
            if side != NONE {
                m.link(t + 1, side);
            }
            side = t + 2;
            new.push(t);
            v = w;
        }
        let to = v;
        m.next[from] = p;
        m.prev[p] = from;
        m.next[p] = to;
        m.prev[to] = p;
        m.edge[from] = new[0] + 1;
        m.edge[p] = side;
        for t in new {
            m.legalize(t, &mut todo);
        }
    }
    m.corners
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(mut at: Vec<(i64, i64)>) {
        at.sort_unstable();
        at.dedup();
        let t = triangulate(&at);
        // No point inside any circle, every triangle turns one way.
        for c in t.chunks(3) {
            let (a, b, d) = (at[c[0]], at[c[1]], at[c[2]]);
            assert!(turn(a, b, d) > 0, "{c:?}");
            assert!(at.iter().all(|&p| !in_circle(a, b, d, p)), "{c:?}");
        }
        // The triangles cover the hull: twice their area is that of the hull.
        let area: i128 = t
            .chunks(3)
            .map(|c| turn(at[c[0]], at[c[1]], at[c[2]]))
            .sum();
        let half = |it: &mut dyn Iterator<Item = (i64, i64)>| {
            let mut h: Vec<(i64, i64)> = Vec::new();
            for p in it {
                while h.len() > 1 && turn(h[h.len() - 2], h[h.len() - 1], p) <= 0 {
                    h.pop();
                }
                h.push(p);
            }
            h.pop();
            h
        };
        let mut hull = half(&mut at.iter().copied());
        hull.extend(half(&mut at.iter().rev().copied()));
        let want: i128 = (1..hull.len().saturating_sub(1))
            .map(|i| turn(hull[0], hull[i], hull[i + 1]))
            .sum();
        assert_eq!(area, want);
    }

    #[test]
    fn random_grid_and_collinear_points() {
        let mut seed = 7u64;
        let mut next = |m: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((seed >> 33) % m) as i64
        };
        for n in [3, 4, 10, 60, 250] {
            check((0..n).map(|_| (next(1000), next(1000))).collect());
            check((0..n).map(|_| (next(8), next(8))).collect());
        }
        check((0..30).map(|i| (i % 6, i / 6)).collect());
        // A line first, the fan's apex on either side.
        check(vec![(0, 0), (0, 1), (0, 2), (0, 3), (1, 1)]);
        check(vec![(0, 0), (1, 0), (2, 0), (3, 0), (4, 5), (5, -0)]);
        check(vec![(0, 9), (1, 9), (2, 9), (3, 9), (4, 1)]);
        assert!(triangulate(&[(0, 0), (1, 1), (2, 2)]).is_empty());
    }
}
