use crate::catalog::FreeCurve;

/// A natural cubic spline with two fixed endpoints and up to eight free
/// nodes. Both the graph and the renderer use this evaluation path.
pub struct NaturalCurve {
    points: [[f64; 2]; 10],
    second: [f64; 10],
    last: usize,
}

impl NaturalCurve {
    pub fn new(channel: &FreeCurve) -> Option<Self> {
        if !channel.active || !channel.valid() {
            return None;
        }
        let last = usize::from(channel.count) + 1;
        let mut points = [[0.; 2]; 10];
        for (p, node) in points[1..last].iter_mut().zip(channel.nodes) {
            *p = node.map(f64::from);
        }
        points[last] = [1.; 2];

        // Solve for the second derivatives; both endpoint curvatures are zero.
        let mut upper = [0.; 10];
        let mut second = [0.; 10];
        for i in 1..last {
            let [x, y] = points[i];
            let h = x - points[i - 1][0];
            let k = points[i + 1][0] - x;
            let slopes = (points[i + 1][1] - y) / k - (y - points[i - 1][1]) / h;
            let pivot = 2. * (h + k) - h * upper[i - 1];
            upper[i] = k / pivot;
            second[i] = (6. * slopes - h * second[i - 1]) / pivot;
        }
        for i in (1..last).rev() {
            second[i] -= upper[i] * second[i + 1];
        }
        Some(Self {
            points,
            second,
            last,
        })
    }

    pub fn value(&self, x: f64) -> f64 {
        let x = x.clamp(0., 1.);
        let j = self.points[..=self.last]
            .partition_point(|p| p[0] < x)
            .max(1);
        let i = j - 1;
        let h = self.points[j][0] - self.points[i][0];
        let b = (x - self.points[i][0]) / h;
        let a = 1. - b;
        let linear = a * self.points[i][1] + b * self.points[j][1];
        let bend = a * (a * a - 1.) * self.second[i] + b * (b * b - 1.) * self.second[j];
        (linear + bend * h * h / 6.).clamp(0., 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_boundaries_nodes_and_overshoot() {
        let mut c = FreeCurve {
            active: true,
            ..Default::default()
        };
        assert_eq!(NaturalCurve::new(&c).unwrap().value(0.75), 0.75);
        c.insert([0.5, 0.75]).unwrap();
        let s = NaturalCurve::new(&c).unwrap();
        // At 1/4 the natural cubic gives 27/64 instead of the linear 3/8.
        assert_eq!(s.value(0.25), 27. / 64.);
        assert_eq!(s.value(0.5), 0.75);
        assert_eq!(s.value(0.75), 59. / 64.);
        for i in [1, 2, 3, 4, 6, 7, 8] {
            c.insert([i as f32 / 10., (i % 2) as f32]).unwrap();
        }
        let s = NaturalCurve::new(&c).unwrap();
        for [x, y] in c.nodes {
            assert_eq!(s.value(f64::from(x)), f64::from(y));
        }
        for n in 0..=1000 {
            assert!((0.0..=1.0).contains(&s.value(f64::from(n) / 1000.)));
        }
        c.count = 9;
        assert!(NaturalCurve::new(&c).is_none());
    }
}
