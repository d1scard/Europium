//! Small animation helpers with CSS-style cubic-bezier timing, so motion
//! matches the original (sidebar 140 ms "swing", tree 100 ms, icons 140 ms
//! ease-in-out, tabs 200 ms ...).
//!
//! Values are kept in egui's temporary memory keyed by `Id`. Changing the
//! target restarts the animation from the current value; the first time an
//! id is seen it starts at its target, so nothing animates on startup.

use egui::{Context, Id};

/// Cubic-bezier control points `(x1, y1, x2, y2)`.
pub type Curve = (f32, f32, f32, f32);

pub const LINEAR: Curve = (0.0, 0.0, 1.0, 1.0);
pub const EASE: Curve = (0.25, 0.1, 0.25, 1.0);
pub const EASE_IN_OUT: Curve = (0.42, 0.0, 0.58, 1.0);
/// `--anim-motion-swing`, used for sidebars.
pub const SWING: Curve = (0.0, 0.55, 0.45, 1.0);
/// Tree item expand (`cubic-bezier(.3, .2, .5, 1)`).
pub const TREE_OPEN: Curve = (0.3, 0.2, 0.5, 1.0);
/// Tree item collapse (`cubic-bezier(.02, .01, .47, 1)`).
pub const TREE_CLOSE: Curve = (0.02, 0.01, 0.47, 1.0);

/// Evaluate a CSS cubic-bezier timing function at progress `x` in 0..=1.
pub fn bezier(c: Curve, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if c == LINEAR || x == 0.0 || x == 1.0 {
        return x;
    }
    let (x1, y1, x2, y2) = c;
    let sample = |a1: f32, a2: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a1 + 3.0 * u * t * t * a2 + t * t * t
    };
    let slope = |a1: f32, a2: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * a1 + 6.0 * u * t * (a2 - a1) + 3.0 * t * t * (1.0 - a2)
    };
    // Newton-Raphson, falling back to bisection where the slope is flat.
    let mut t = x;
    for _ in 0..8 {
        let err = sample(x1, x2, t) - x;
        if err.abs() < 1e-5 {
            return sample(y1, y2, t);
        }
        let d = slope(x1, x2, t);
        if d.abs() < 1e-6 {
            break;
        }
        t = (t - err / d).clamp(0.0, 1.0);
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    t = x;
    for _ in 0..40 {
        let v = sample(x1, x2, t);
        if (v - x).abs() < 1e-5 {
            break;
        }
        if v < x {
            lo = t;
        } else {
            hi = t;
        }
        t = (lo + hi) / 2.0;
    }
    sample(y1, y2, t)
}

#[derive(Clone, Copy)]
struct State {
    from: f32,
    to: f32,
    start: f64,
    secs: f32,
    curve: Curve,
}

impl State {
    fn at(&self, now: f64) -> (f32, bool) {
        if self.secs <= 0.0 {
            return (self.to, false);
        }
        if now < self.start {
            return (self.from, true);
        }
        let p = ((now - self.start) as f32 / self.secs).clamp(0.0, 1.0);
        (self.from + (self.to - self.from) * bezier(self.curve, p), p < 1.0)
    }
}

/// Animate towards `target` over `secs` with `curve`; returns the current value.
pub fn value(ctx: &Context, id: Id, target: f32, secs: f32, curve: Curve) -> f32 {
    let now = ctx.input(|i| i.time);
    let id = id.with("europium-anim");
    let st = ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_insert_with(id, || State { from: target, to: target, start: now, secs, curve });
        if st.to != target {
            let (cur, _) = st.at(now);
            *st = State { from: cur, to: target, start: now, secs, curve };
        }
        *st
    });
    let (v, running) = st.at(now);
    if running {
        ctx.request_repaint();
    }
    v
}

/// Like [`value`], but a change only starts moving after `delay` seconds
/// (CSS `transition-delay`).
pub fn value_delayed(ctx: &Context, id: Id, target: f32, secs: f32, curve: Curve, delay: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let id = id.with("europium-anim");
    let st = ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_insert_with(id, || State { from: target, to: target, start: now, secs, curve });
        if st.to != target {
            let (cur, _) = st.at(now);
            *st = State { from: cur, to: target, start: now + delay as f64, secs, curve };
        }
        *st
    });
    let (v, running) = st.at(now);
    if running || now < st.start {
        ctx.request_repaint();
    }
    v
}

/// Animate from `from` to `to` the first time `id` is seen (an element
/// appearing), and hold `to` afterwards.
pub fn appear(ctx: &Context, id: Id, from: f32, to: f32, secs: f32, curve: Curve) -> f32 {
    let now = ctx.input(|i| i.time);
    let id = id.with("europium-anim");
    let st = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || State { from, to, start: now, secs, curve }));
    let (v, running) = st.at(now);
    if running {
        ctx.request_repaint();
    }
    v
}

/// Like [`value`] for a 0/1 flag.
pub fn ease(ctx: &Context, id: Id, on: bool, secs: f32, curve: Curve) -> f32 {
    value(ctx, id, if on { 1.0 } else { 0.0 }, secs, curve)
}

/// Jump to `v` immediately (no animation), e.g. while a sidebar is dragged.
pub fn set(ctx: &Context, id: Id, v: f32) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(id.with("europium-anim"), State { from: v, to: v, start: now, secs: 0.0, curve: LINEAR }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezier_endpoints_and_shape() {
        for c in [EASE, EASE_IN_OUT, SWING, TREE_OPEN, TREE_CLOSE] {
            assert_eq!(bezier(c, 0.0), 0.0);
            assert_eq!(bezier(c, 1.0), 1.0);
            let mut prev = 0.0;
            for i in 1..=20 {
                let v = bezier(c, i as f32 / 20.0);
                assert!(v >= prev - 1e-4, "monotonic");
                prev = v;
            }
        }
        // Symmetric ease-in-out passes the midpoint.
        assert!((bezier(EASE_IN_OUT, 0.5) - 0.5).abs() < 1e-3);
        // "Swing" front-loads motion: most of the distance in the first half,
        // matching the sidebar width samples measured in the original
        // (300 -> 18.6 px at ~60% of 140 ms).
        assert!(bezier(SWING, 0.5) > 0.8);
    }
}
