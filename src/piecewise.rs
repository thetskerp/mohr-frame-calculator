//! Exact, internal piecewise representation of member force diagrams.
//!
//! The local coordinate and force signs follow [`crate::fem::MemberResult::at`].
//! Concentrated actions create a new interval and retain distinct left and
//! right limits. No sampling or project format changes are needed.

use crate::fem::{MemberResult, PointLoad, SectionForces};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForceQuantity {
    Moment,
    Normal,
    Shear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitSide {
    Left,
    Right,
}

/// `c[0] + c[1] * x + c[2] * x²`, where `x` is the member's local coordinate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForcePolynomial {
    pub c: [f64; 3],
}

impl ForcePolynomial {
    pub fn at(self, x: f64) -> f64 {
        (self.c[2] * x + self.c[1]) * x + self.c[0]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ForceInterval {
    pub start: f64,
    pub end: f64,
    pub moment: ForcePolynomial,
    pub normal: ForcePolynomial,
    pub shear: ForcePolynomial,
}

impl ForceInterval {
    pub fn polynomial(&self, quantity: ForceQuantity) -> ForcePolynomial {
        match quantity {
            ForceQuantity::Moment => self.moment,
            ForceQuantity::Normal => self.normal,
            ForceQuantity::Shear => self.shear,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PiecewiseMemberForces {
    pub length: f64,
    pub intervals: Vec<ForceInterval>,
    end_forces: [f64; 6],
    qx_local: f64,
    qy_local: f64,
    point_loads_local: Vec<PointLoad>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IntegratedProductPart {
    pub start: f64,
    pub end: f64,
    pub value: f64,
}

impl PiecewiseMemberForces {
    /// Exact signed area under one member-force diagram.
    pub fn integrate_quantity(&self, quantity: ForceQuantity) -> f64 {
        self.intervals
            .iter()
            .map(|interval| {
                let polynomial = interval.polynomial(quantity);
                let start = interval.start;
                let width = interval.end - start;
                polynomial.at(start) * width
                    + (polynomial.c[1] + 2.0 * polynomial.c[2] * start) * width * width / 2.0
                    + polynomial.c[2] * width * width * width / 3.0
            })
            .sum()
    }

    pub fn from_member(member: &MemberResult) -> Result<Self, String> {
        if !member.length.is_finite() || member.length <= 0.0 {
            return Err("Длина стержня должна быть положительной и конечной".into());
        }
        if member.end_forces.iter().any(|value| !value.is_finite())
            || !member.qx_local.is_finite()
            || !member.qy_local.is_finite()
            || member.point_loads_local.iter().any(|p| {
                !p.xi.is_finite()
                    || !(0.0..=1.0).contains(&p.xi)
                    || !p.fx.is_finite()
                    || !p.fy.is_finite()
                    || !p.mz.is_finite()
            })
        {
            return Err("Усилия и положения нагрузок должны быть конечными".into());
        }

        let length = member.length;
        let mut boundaries = vec![0.0, length];
        for load in &member.point_loads_local {
            let x = load.xi * length;
            if x > 0.0 && x < length {
                boundaries.push(x);
            }
        }
        boundaries.sort_by(f64::total_cmp);
        boundaries.dedup();

        let mut intervals = Vec::with_capacity(boundaries.len() - 1);
        for pair in boundaries.windows(2) {
            let start = pair[0];
            let end = pair[1];
            let mut normal = [-member.end_forces[0], -member.qx_local, 0.0];
            let mut shear = [member.end_forces[1], member.qy_local, 0.0];
            let mut moment = [
                -member.end_forces[2],
                member.end_forces[1],
                member.qy_local / 2.0,
            ];
            for load in &member.point_loads_local {
                let at = load.xi * length;
                if at <= start {
                    normal[0] -= load.fx;
                    shear[0] += load.fy;
                    moment[0] -= load.fy * at + load.mz;
                    moment[1] += load.fy;
                }
            }
            intervals.push(ForceInterval {
                start,
                end,
                moment: ForcePolynomial { c: moment },
                normal: ForcePolynomial { c: normal },
                shear: ForcePolynomial { c: shear },
            });
        }

        Ok(Self {
            length,
            intervals,
            end_forces: member.end_forces,
            qx_local: member.qx_local,
            qy_local: member.qy_local,
            point_loads_local: member.point_loads_local.clone(),
        })
    }

    /// Returns the limiting value at a load position. At an ordinary point
    /// both sides agree; at a concentrated moment only `m` jumps.
    pub fn value_at(&self, x: f64, side: LimitSide) -> SectionForces {
        let x = x.clamp(0.0, self.length);
        let mut n = -self.end_forces[0] - self.qx_local * x;
        let mut q = self.end_forces[1] + self.qy_local * x;
        let mut m = -self.end_forces[2] + self.end_forces[1] * x + self.qy_local * x * x / 2.0;
        for load in &self.point_loads_local {
            let at = load.xi * self.length;
            if at < x || (at == x && side == LimitSide::Right) {
                n -= load.fx;
                q += load.fy;
                m += load.fy * (x - at) - load.mz;
            }
        }
        SectionForces { n, q, m }
    }

    /// Exact integral of two force polynomials over the whole member.
    /// Boundaries from both diagrams are merged, so their load positions may
    /// differ. This is the operation used in virtual-work coefficients.
    pub fn integrate_product(
        &self,
        other: &Self,
        self_quantity: ForceQuantity,
        other_quantity: ForceQuantity,
    ) -> Result<f64, String> {
        Ok(self
            .integrate_product_parts(other, self_quantity, other_quantity)?
            .iter()
            .map(|part| part.value)
            .sum())
    }

    /// Exact contributions on the union of both diagrams' breakpoints.
    /// These are the individual steps recorded by classroom calculations.
    pub fn integrate_product_parts(
        &self,
        other: &Self,
        self_quantity: ForceQuantity,
        other_quantity: ForceQuantity,
    ) -> Result<Vec<IntegratedProductPart>, String> {
        if self.length != other.length {
            return Err("Нельзя перемножить эпюры стержней разной длины".into());
        }
        let mut boundaries = Vec::with_capacity(self.intervals.len() + other.intervals.len() + 2);
        boundaries.push(0.0);
        boundaries.push(self.length);
        boundaries.extend(self.intervals.iter().map(|interval| interval.start));
        boundaries.extend(other.intervals.iter().map(|interval| interval.start));
        boundaries.sort_by(f64::total_cmp);
        boundaries.dedup();

        let mut parts = Vec::with_capacity(boundaries.len().saturating_sub(1));
        for pair in boundaries.windows(2) {
            let start = pair[0];
            let end = pair[1];
            let midpoint = start + (end - start) / 2.0;
            let left = self
                .intervals
                .iter()
                .find(|interval| interval.start <= midpoint && midpoint < interval.end)
                .ok_or("Не найден интервал первой эпюры")?;
            let right = other
                .intervals
                .iter()
                .find(|interval| interval.start <= midpoint && midpoint < interval.end)
                .ok_or("Не найден интервал второй эпюры")?;
            parts.push(IntegratedProductPart {
                start,
                end,
                value: integrate_polynomial_product(
                    left.polynomial(self_quantity),
                    right.polynomial(other_quantity),
                    start,
                    end,
                ),
            });
        }
        Ok(parts)
    }
}

fn integrate_polynomial_product(
    left: ForcePolynomial,
    right: ForcePolynomial,
    start: f64,
    end: f64,
) -> f64 {
    // Shift to the interval start to avoid cancellation of large powers of x.
    let a = [
        left.at(start),
        left.c[1] + 2.0 * left.c[2] * start,
        left.c[2],
    ];
    let b = [
        right.at(start),
        right.c[1] + 2.0 * right.c[2] * start,
        right.c[2],
    ];
    let mut product = [0.0; 5];
    for (i, ai) in a.into_iter().enumerate() {
        for (j, bj) in b.into_iter().enumerate() {
            product[i + j] += ai * bj;
        }
    }
    let width = end - start;
    let mut power = width;
    let mut integral = 0.0;
    for (degree, coefficient) in product.into_iter().enumerate() {
        integral += coefficient * power / (degree + 1) as f64;
        power *= width;
    }
    integral
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(length: f64) -> MemberResult {
        MemberResult {
            length,
            end_forces: [0.0; 6],
            qx_local: 0.0,
            qy_local: 0.0,
            point_loads_local: Vec::new(),
        }
    }

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= 1e-10 * expected.abs().max(1.0),
            "{actual} != {expected}"
        );
    }

    #[test]
    fn intervals_match_member_result_on_both_sides_of_loads() {
        let mut source = member(4.0);
        source.end_forces = [1.0, 2.0, 3.0, 0.0, 0.0, 0.0];
        source.qx_local = 0.5;
        source.qy_local = -1.0;
        source.point_loads_local.push(PointLoad {
            xi: 0.5,
            fx: 3.0,
            fy: -5.0,
            mz: 7.0,
        });
        let epure = PiecewiseMemberForces::from_member(&source).unwrap();
        assert_eq!(epure.intervals.len(), 2);
        for interval in &epure.intervals {
            let x = (interval.start + interval.end) / 2.0;
            let expected = source.at(x);
            close(interval.normal.at(x), expected.n);
            close(interval.shear.at(x), expected.q);
            close(interval.moment.at(x), expected.m);
        }
        let before = epure.value_at(2.0, LimitSide::Left);
        let after = epure.value_at(2.0, LimitSide::Right);
        close(after.n - before.n, -3.0);
        close(after.q - before.q, -5.0);
        close(after.m - before.m, -7.0);
    }

    #[test]
    fn coincident_loads_share_one_boundary() {
        let mut source = member(4.0);
        source.point_loads_local = vec![
            PointLoad {
                xi: 0.5,
                fx: 1.0,
                fy: 2.0,
                mz: 3.0,
            },
            PointLoad {
                xi: 0.5,
                fx: 4.0,
                fy: 5.0,
                mz: 6.0,
            },
        ];
        let epure = PiecewiseMemberForces::from_member(&source).unwrap();
        assert_eq!(epure.intervals.len(), 2);
        let before = epure.value_at(2.0, LimitSide::Left);
        let after = epure.value_at(2.0, LimitSide::Right);
        close(after.n - before.n, -5.0);
        close(after.q - before.q, 7.0);
        close(after.m - before.m, -9.0);
    }

    #[test]
    fn product_integrates_over_union_of_different_load_positions() {
        let mut first = member(4.0);
        first.point_loads_local.push(PointLoad {
            xi: 0.25,
            fx: 0.0,
            fy: 1.0,
            mz: 0.0,
        });
        let mut second = member(4.0);
        second.point_loads_local.push(PointLoad {
            xi: 0.75,
            fx: 0.0,
            fy: 1.0,
            mz: 0.0,
        });
        let first = PiecewiseMemberForces::from_member(&first).unwrap();
        let second = PiecewiseMemberForces::from_member(&second).unwrap();
        close(
            first
                .integrate_product(&second, ForceQuantity::Moment, ForceQuantity::Moment)
                .unwrap(),
            4.0 / 3.0,
        );
        close(
            first
                .integrate_product(&first, ForceQuantity::Moment, ForceQuantity::Moment)
                .unwrap(),
            9.0,
        );
    }

    #[test]
    fn quadratic_moments_are_integrated_without_sampling() {
        let mut source = member(4.0);
        source.qy_local = -2.0;
        let epure = PiecewiseMemberForces::from_member(&source).unwrap();
        close(
            epure
                .integrate_product(&epure, ForceQuantity::Moment, ForceQuantity::Moment)
                .unwrap(),
            1024.0 / 5.0,
        );
    }

    #[test]
    fn endpoint_actions_have_distinct_limits_without_zero_length_intervals() {
        let mut source = member(2.0);
        source.point_loads_local = vec![
            PointLoad {
                xi: 0.0,
                fx: 2.0,
                fy: 3.0,
                mz: 4.0,
            },
            PointLoad {
                xi: 1.0,
                fx: 5.0,
                fy: 6.0,
                mz: 7.0,
            },
        ];
        let epure = PiecewiseMemberForces::from_member(&source).unwrap();
        assert_eq!(epure.intervals.len(), 1);
        close(epure.value_at(0.0, LimitSide::Left).m, 0.0);
        close(epure.value_at(0.0, LimitSide::Right).m, -4.0);
        close(epure.value_at(2.0, LimitSide::Left).m, 2.0);
        close(epure.value_at(2.0, LimitSide::Right).m, -5.0);
    }
}
