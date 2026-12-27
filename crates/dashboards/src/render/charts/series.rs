use super::{Frame, esc, label, scale, short, span, svg};
use std::fmt::Write;

const LEFT: f64 = 86.;
const WIDTH: f64 = 414.;
const BOTTOM: f64 = 209.;
const HEIGHT: f64 = 188.;

struct Axis {
    min: f64,
    max: f64,
}

impl Axis {
    fn new(min: f64, max: f64) -> Option<Self> {
        // Avoid a visually meaningful difference between ticks printed identically.
        if min != max && scale(min) == scale(max) {
            return None;
        }
        Some(Self { min, max })
    }
    fn at(&self, v: f64) -> f64 {
        if self.min == self.max { 0.5 } else { (v - self.min) / (self.max - self.min) }
    }
    fn y(&self, v: f64) -> f64 {
        BOTTOM - HEIGHT * self.at(v)
    }
    fn grid(&self) -> String {
        let mut s = String::new();
        let mut ticks = vec![self.min, self.max];
        if self.min < 0. && self.max > 0. {
            ticks.push(0.)
        }
        if self.min == self.max {
            ticks.truncate(1);
        }
        for v in ticks {
            let y = self.y(v);
            let style = if v == 0. { "axis" } else { "gridline" };
            let _ = write!(s, r#"<path class="{style}" d="M{LEFT} {y:.2}h{WIDTH}"/>"#);
            if v == 0. || self.min >= 0. || self.max <= 0. || (y - self.y(0.)).abs() > 17. {
                s += &label(LEFT - 8., y + 4., "end", &scale(v));
            }
        }
        s
    }
}

fn ends(first: &str, last: &str, count: usize) -> String {
    if count == 1 {
        return label(LEFT + WIDTH / 2., 234., "middle", &short(first, 28));
    }
    label(LEFT, 234., "start", &short(first, 16)) + &label(LEFT + WIDTH, 234., "end", &short(last, 16))
}

pub(super) fn cartesian(f: &Frame, kind: &str, stacked: bool, horizontal: bool) -> Option<String> {
    let m = f.headers.len() - 1;
    let series = (1..=m).map(|i| f.numbers(i)).collect::<Option<Vec<_>>>()?;
    let len = f.rows.len();
    let mut sums = vec![0.; len];
    let (mut lo, mut hi) = (0.0_f64, 0.0_f64);
    for values in &series {
        for (i, &n) in values.iter().enumerate() {
            if stacked && n < 0. {
                return None;
            }
            sums[i] += n;
            lo = lo.min(n);
            hi = hi.max(if stacked { sums[i] } else { n });
        }
    }
    if lo == hi {
        return None;
    }
    let a = Axis::new(lo, hi)?;
    if horizontal && m == 1 {
        return horizontal_bars(f, &series[0], &a);
    }
    let mut s = a.grid();
    let slot = WIDTH / len as f64;
    let x = |i: usize| LEFT + (i as f64 + 0.5) * slot;
    let mut base = vec![0.; len];
    for (k, values) in series.iter().enumerate() {
        let y = |i: usize| a.y(base[i] + values[i]);
        if kind == "bar" {
            let w = slot * 0.76 / if stacked { 1. } else { m as f64 };
            let off = if stacked { 0. } else { k as f64 * w };
            for (i, b) in base.iter().enumerate() {
                let x = x(i) - slot * 0.38 + off;
                let top = y(i).min(a.y(*b));
                let h = (a.y(*b) - y(i)).abs();
                let _ = write!(
                    s,
                    r#"<rect class="c{k}" fill="currentColor" x="{x:.3}" y="{top:.3}" width="{w:.3}" height="{h:.3}"/>"#
                );
            }
        } else {
            let mut line = String::new();
            for i in 0..len {
                let _ = write!(line, "{:.2},{:.2} ", x(i), y(i));
            }
            if kind == "area" {
                let mut shape = line.clone();
                for (i, b) in base.iter().enumerate().rev() {
                    let _ = write!(shape, "{:.2},{:.2} ", x(i), a.y(*b));
                }
                let alpha = if stacked { "0.58" } else { "0.16" };
                let _ = write!(
                    s,
                    r#"<polygon class="c{k}" fill="currentColor" fill-opacity="{alpha}" points="{shape}"/>"#
                );
            }
            let _ = write!(
                s,
                r#"<polyline class="c{k}" stroke="currentColor" stroke-width="2.3" stroke-linejoin="round" points="{line}"/>"#
            );
            if len <= 35 {
                for i in 0..len {
                    let _ = write!(
                        s,
                        r#"<circle class="c{k}" cx="{:.2}" cy="{:.2}" r="3" fill="currentColor"/>"#,
                        x(i),
                        y(i)
                    );
                }
            }
        }
        if stacked {
            for (b, n) in base.iter_mut().zip(values) {
                *b += n;
            }
        }
    }
    // Anchor labels under their observations. Choose equally spaced indices
    // without repeating a date when the series is short.
    let count = len.min(5);
    for i in 0..count {
        let index = (i * (len - 1) + (count - 1) / 2) / (count - 1).max(1);
        let (anchor, limit) = if count == 1 {
            ("middle", 26)
        } else if x(index) > LEFT + WIDTH - 35. {
            ("end", 8)
        } else if x(index) < LEFT + 35. {
            ("start", 8)
        } else {
            ("middle", 8)
        };
        s += &label(x(index), 234., anchor, &short(&f.rows[index][0], limit));
    }
    Some(svg(246, s) + &f.key())
}

fn horizontal_bars(f: &Frame, values: &[f64], axis: &Axis) -> Option<String> {
    if values.len() > 60 {
        return None;
    }
    let x = |n| 152. + axis.at(n) * 351.;
    let mut s = String::new();
    for (i, row) in f.rows.iter().enumerate() {
        let y = 14. + i as f64 * 25.;
        let left = x(0.).min(x(values[i]));
        let width = (x(0.) - x(values[i])).abs();
        s += &label(142., y + 4., "end", &short(&row[0], 14));
        let _ = write!(
            s,
            r#"<rect class="c0" fill="currentColor" x="{left:.2}" y="{:.2}" width="{width:.2}" height="14" rx="2"/>"#,
            y - 7.
        );
    }
    let h = f.rows.len() * 25 + 3;
    let _ = write!(s, r#"<path class="axis" d="M{:.2} 2v{h}"/>"#, x(0.));
    Some(svg(h, s) + &f.key())
}

pub(super) fn scatter(f: &Frame) -> Option<String> {
    let (xs, ys) = (f.numbers(0)?, f.numbers(1)?);
    let (left, right) = span(&xs);
    let (lo, hi) = span(&ys);
    let (a, b) = (Axis::new(left, right)?, Axis::new(lo, hi)?);
    let mut s = b.grid();
    for (i, (x, y)) in xs.into_iter().zip(ys).enumerate() {
        let _ = write!(
            s,
            r#"<circle class="c0" cx="{:.2}" cy="{:.2}" r="4" fill="currentColor" fill-opacity="0.68"><title>{}</title></circle>"#,
            LEFT + WIDTH * a.at(x),
            b.y(y),
            esc(&f.rows[i].join(" · "))
        );
    }
    s += &ends(&scale(left), &scale(right), if left == right { 1 } else { 2 });
    Some(svg(244, s) + &format!("<div class=key>↔ {} · ↕ {}</div>", esc(&f.headers[0]), esc(&f.headers[1])))
}

fn day(date: &str) -> Option<chrono::NaiveDate> {
    let value = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    (date.len() == 10 && value.to_string() == date).then_some(value)
}

pub(super) fn candles(f: &Frame) -> Option<String> {
    let mut quotes = std::collections::BTreeMap::new();
    let (o, h, l, c) = (f.numbers(1)?, f.numbers(2)?, f.numbers(3)?, f.numbers(4)?);
    for (i, row) in f.rows.iter().enumerate() {
        if h[i] < o[i].max(c[i]) || l[i] > o[i].min(c[i]) || quotes.insert(day(&row[0])?, i).is_some() {
            return None;
        }
    }
    let axis = Axis::new(span(&l).0, span(&h).1)?;
    let mut s = axis.grid();
    let w = WIDTH / quotes.len() as f64;
    for (j, &i) in quotes.values().enumerate() {
        let x = LEFT + (j as f64 + 0.5) * w;
        let color = if c[i] >= o[i] { 0 } else { 2 };
        let thick = (w * 0.65).min(23.);
        let _ = write!(
            s,
            r#"<g class="c{color}" stroke="currentColor"><path d="M{x:.2} {:.2}V{:.2}"/><path d="M{x:.2} {:.2}V{:.2}" stroke-width="{thick:.2}"/><path d="M{:.2} {:.2}h{:.2}"/></g>"#,
            axis.y(h[i]),
            axis.y(l[i]),
            axis.y(o[i]),
            axis.y(c[i]),
            x - thick / 2.,
            axis.y(c[i]),
            thick
        );
    }
    s += &ends(
        &quotes.first_key_value()?.0.to_string(),
        &quotes.last_key_value()?.0.to_string(),
        quotes.len(),
    );
    Some(svg(243, s))
}

pub(super) fn timeline(f: &Frame) -> Option<String> {
    let spans = f
        .rows
        .iter()
        .map(|r| {
            let (a, b) = (day(&r[1])?, day(&r[2])?);
            (a <= b).then_some((a, b))
        })
        .collect::<Option<Vec<_>>>()?;
    let start = spans.iter().map(|t| t.0).min()?;
    let end = spans.iter().map(|t| t.1).max()?;
    let unit = 350. / ((end - start).num_days() + 1) as f64;
    let mut s = label(156., 17., "start", &start.to_string()) + &label(506., 17., "end", &end.to_string());
    let mut groups = Vec::new();
    for (i, (a, b)) in spans.into_iter().enumerate() {
        let row = &f.rows[i];
        let group = row.get(3).map(String::as_str).unwrap_or_default();
        if !groups.contains(&group) {
            groups.push(group);
        }
        let k = groups.iter().position(|g| *g == group)? % 6;
        let (x, y, w) = (
            156. + (a - start).num_days() as f64 * unit,
            34. + i as f64 * 25.,
            ((b - a).num_days() + 1) as f64 * unit,
        );
        s += &label(145., y + 5., "end", &short(&row[0], 14));
        let _ = write!(
            s,
            r#"<rect class="c{k}" x="{x:.2}" y="{:.2}" width="{w:.3}" height="14" rx="2" fill="currentColor"><title>{}</title></rect>"#,
            y - 7.,
            esc(&row.join(" · "))
        );
    }
    let mut picture = svg(26 + f.rows.len() * 25, s);
    if groups.iter().all(|s| !s.is_empty()) {
        picture += &super::legend(groups.into_iter());
    }
    Some(picture)
}
