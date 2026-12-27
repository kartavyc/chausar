use super::{Frame, esc, label, legend, scale, short, span, svg};
use std::fmt::Write;

fn sizes(f: &Frame) -> Option<(Vec<f64>, f64)> {
    let values = f.numbers(1)?;
    let (lo, hi) = span(&values);
    (lo >= 0. && hi > 0.).then_some((values, hi))
}

pub(super) fn pie(f: &Frame) -> Option<String> {
    let (values, _) = sizes(f)?;
    let total = values.iter().sum::<f64>();
    let mut before = 0.0;
    let mut s = String::new();
    for (i, v) in values.iter().enumerate() {
        let pct = v / total * 100.;
        if pct == 0. {
            continue;
        }
        let k = i % 6;
        let _ = write!(
            s,
            r#"<circle class="c{k}" cx="260" cy="116" r="88" stroke="currentColor" stroke-width="51" pathLength="100" stroke-dasharray="{pct:.6} 100" stroke-dashoffset="-{before:.6}" transform="rotate(-90 260 116)"><title>{} · {:.1}%</title></circle>"#,
            esc(&f.rows[i][0]),
            pct
        );
        before += pct;
    }
    let parts = f
        .rows
        .iter()
        .zip(values)
        .map(|(r, n)| format!("{} · {:.1}%", r[0], n / total * 100.))
        .collect::<Vec<_>>();
    Some(svg(232, s) + &legend(parts.iter().map(String::as_str)))
}

pub(super) fn gauge(f: &Frame) -> Option<String> {
    let (v, goal) = (f.numbers(0)?[0], f.numbers(1)?[0]);
    if v < 0. || goal <= 0. {
        return None;
    }
    let percentage = v / goal * 100.;
    let k = if percentage > 100. { 2 } else { 0 };
    let amount = if percentage > 9999. { scale(percentage) } else { format!("{percentage:.1}") };
    let arc = "M100 186A160 160 0 0 1 420 186";
    Some(svg(
        218,
        format!(
            r#"<path d="{arc}" stroke="var(--line)" stroke-width="29"/><path class="c{k}" d="{arc}" stroke="currentColor" stroke-width="29" pathLength="100" stroke-dasharray="{:.4} 100"/><text class="amount" x="260" y="165" text-anchor="middle">{amount}%</text>"#,
            percentage.min(100.)
        ),
    ))
}

pub(super) fn radar(f: &Frame) -> Option<String> {
    let values = (1..f.headers.len()).map(|i| f.numbers(i)).collect::<Option<Vec<_>>>()?;
    let top = values.iter().flatten().copied().fold(0., f64::max);
    if top == 0. || values.iter().flatten().any(|n| *n < 0.) {
        return None;
    }
    let n = f.rows.len();
    let point = |i: usize, r: f64| {
        let angle = std::f64::consts::TAU * i as f64 / n as f64;
        (260. + r * angle.sin(), 144. - r * angle.cos())
    };
    let polygon = |radii: &[f64]| {
        let mut points = String::new();
        for (i, &r) in radii.iter().enumerate() {
            let (x, y) = point(i, r);
            let _ = write!(points, "{x:.2},{y:.2} ");
        }
        points
    };
    let mut s = String::new();
    for radius in [25., 50., 75., 100.] {
        let _ = write!(s, r#"<polygon class="gridline" points="{}"/>"#, polygon(&vec![radius; n]));
    }
    for (i, row) in f.rows.iter().enumerate() {
        let (x, y) = point(i, 123.);
        let anchor = if (x - 260.).abs() < 1. {
            "middle"
        } else if x > 260. {
            "start"
        } else {
            "end"
        };
        s += &label(x, y + 4., anchor, &short(&row[0], 10));
    }
    for (i, vs) in values.iter().enumerate() {
        let points = polygon(&vs.iter().map(|v| v / top * 100.).collect::<Vec<_>>());
        let _ = write!(
            s,
            r#"<polygon class="c{i}" stroke="currentColor" fill="currentColor" fill-opacity="0.11" stroke-width="2" points="{points}"/>"#
        );
    }
    Some(svg(288, s) + &f.key() + &format!("<div class=key>0 – {}</div>", scale(top)))
}

pub(super) fn funnel(f: &Frame) -> Option<String> {
    let (values, hi) = sizes(f)?;
    let mut s = String::new();
    for (i, v) in values.iter().enumerate() {
        let y = i as f64 * 29. + 5.;
        let w = v / hi * 297.;
        s += &label(145., y + 15., "end", &short(&f.rows[i][0], 14));
        s += &label(515., y + 15., "end", &scale(*v));
        let _ = write!(
            s,
            r#"<rect class="c0" fill="currentColor" width="{w:.2}" height="21" x="{:.2}" y="{y}" rx="3"/>"#,
            301. - w / 2.
        );
    }
    Some(svg(6 + values.len() * 29, s))
}

pub(super) fn heatmap(f: &Frame) -> Option<String> {
    let values = f.numbers(1)?;
    let (lo, hi) = span(&values);
    let mut s = String::from("<div class=matrix>");
    for (row, v) in f.rows.iter().zip(values) {
        let weight = if hi == lo { 0.5 } else { (v - lo) / (hi - lo) };
        let _ = write!(
            s,
            r#"<div style="background:rgba(47,182,124,{:.3})">{}<b>{}</b></div>"#,
            0.04 + weight * 0.35,
            esc(&row[0]),
            esc(&row[1])
        );
    }
    Some(s + "</div>")
}

/// Balance each column independently. Nodes shared by two stages occupy one
/// position, sized by the larger of incoming and outgoing amounts. Never invent
/// a terminal balance or silently leave out a cycle.
pub(super) fn flows(f: &Frame) -> Option<String> {
    let mut names = Vec::new();
    for r in &f.rows {
        for s in &r[..2] {
            if s.trim().is_empty() {
                return None;
            }
            if !names.contains(&s) {
                names.push(s);
            }
        }
    }
    let n = names.len();
    if n > 40 {
        return None;
    }
    let mut incoming = vec![0.; n];
    let mut outgoing = vec![0.; n];
    let mut edges = Vec::new();
    let at = |s: &String| names.iter().position(|v| v == &s);
    for (r, amount) in f.rows.iter().zip(f.numbers(2)?) {
        let (i, j) = (at(&r[0])?, at(&r[1])?);
        if i == j || amount <= 0. {
            return None;
        }
        outgoing[i] += amount;
        incoming[j] += amount;
        edges.push((i, j, amount));
    }
    let mut layer = vec![0usize; n];
    for _ in 0..n {
        let mut stable = true;
        for &(i, j, _) in &edges {
            if layer[j] <= layer[i] {
                layer[j] = layer[i] + 1;
                stable = false;
            }
        }
        if stable {
            break;
        }
    }
    let depth = *layer.iter().max()?;
    if depth >= n || !(1..=5).contains(&depth) {
        return None;
    }
    let size = (0..n).map(|i| outgoing[i].max(incoming[i])).collect::<Vec<_>>();
    let mut columns = vec![Vec::new(); depth + 1];
    for (i, &l) in layer.iter().enumerate() {
        columns[l].push(i);
    }
    let height = columns.iter().map(|c| c.len() * 47).max()?.max(210);
    let ratio = columns
        .iter()
        .map(|col| (height - col.len() * 27) as f64 / col.iter().map(|&i| size[i]).sum::<f64>())
        .fold(f64::INFINITY, f64::min);
    let mut nodes = String::new();
    let x = |i: usize| 8. + 494. * layer[i] as f64 / depth as f64;
    let mut ys = vec![0.; n];
    for col in columns {
        let mut y = 21.;
        for i in col {
            let h = size[i] * ratio;
            let pos = x(i);
            let anchor = if layer[i] == depth { "end" } else { "start" };
            nodes += &label(
                if anchor == "end" { pos + 10. } else { pos },
                y - 5.,
                anchor,
                &short(names[i], (35 / depth).min(16)),
            );
            let _ = write!(
                nodes,
                r#"<rect class="c{}" x="{pos:.1}" y="{y:.2}" width="10" height="{h:.2}" fill="currentColor"><title>{}</title></rect>"#,
                i % 6,
                esc(names[i])
            );
            ys[i] = y;
            y += h + 27.;
        }
    }
    let mut left = ys.clone();
    let mut right = ys;
    let mut s = String::new();
    for (i, j, amount) in edges {
        let width = amount * ratio;
        let (a, b) = (x(i) + 10., x(j));
        let mid = (a + b) * 0.5;
        let (y, z) = (left[i] + width * 0.5, right[j] + width * 0.5);
        let _ = write!(
            s,
            r#"<path class="c{}" stroke="currentColor" stroke-opacity=".36" stroke-width="{width:.3}" d="M{a:.1} {y:.2}C{mid:.1} {y:.2} {mid:.1} {z:.2} {b:.1} {z:.2}"><title>{} → {} · {amount}</title></path>"#,
            i % 6,
            esc(names[i]),
            esc(names[j])
        );
        left[i] += width;
        right[j] += width;
    }
    Some(svg(height + 6, s + &nodes))
}
