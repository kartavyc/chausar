//! The structure behind a definition: which steps are inside which loop, what must finish before
//! what, and the one rule that decides when a step runs. No database and no clock in here.

use crate::def::{Definition, Edge, Join, Kind, Node, OUT, ports};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

/// A definition with its structure worked out. Edges that point nowhere are ignored here and
/// reported by `validate`.
#[derive(Debug, Clone)]
pub struct Plan {
    pub def: Definition,
    index: HashMap<String, usize>,
    /// Edges in, without those that only close a loop.
    inc: Vec<Vec<usize>>,
    out: Vec<Vec<usize>>,
    /// Innermost loop around each step.
    scope: Vec<Option<usize>>,
    /// Every step inside each loop, at any depth.
    bodies: BTreeMap<usize, BTreeSet<usize>>,
    order: Vec<usize>,
    /// Steps caught in a circle that is not a loop.
    pub circular: Vec<usize>,
}

/// What is known about a step in one round of one scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    /// Still to do, doing or waiting.
    Open,
    /// Finished, leaving by these ways.
    Left(Vec<String>),
    /// Skipped.
    Dead,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Run(usize),
    Skip(usize),
}

impl Plan {
    pub fn new(def: Definition) -> Plan {
        let mut index = HashMap::new();
        for (i, n) in def.nodes.iter().enumerate() {
            index.entry(n.id.clone()).or_insert(i);
        }
        let n = def.nodes.len();
        let ends = |e: &Edge| Some((*index.get(&e.from)?, *index.get(&e.to)?));
        let mut out = vec![vec![]; n];
        for (i, e) in def.edges.iter().enumerate() {
            if let Some((f, _)) = ends(e) {
                out[f].push(i);
            }
        }
        let target = |e: usize| index[&def.edges[e].to];
        let mut bodies = BTreeMap::new();
        for (i, node) in def.nodes.iter().enumerate() {
            if node.kind != Kind::Each {
                continue;
            }
            let mut body = BTreeSet::new();
            let mut todo: VecDeque<usize> = out[i]
                .iter()
                .filter(|e| def.edges[**e].port() == "item")
                .filter(|e| index.contains_key(&def.edges[**e].to))
                .map(|e| target(*e))
                .collect();
            while let Some(x) = todo.pop_front() {
                if x != i && body.insert(x) {
                    todo.extend(
                        out[x].iter().filter(|e| index.contains_key(&def.edges[**e].to)).map(|e| target(*e)),
                    );
                }
            }
            bodies.insert(i, body);
        }
        let scope: Vec<Option<usize>> = (0..n)
            .map(|x| {
                bodies.iter().filter(|(_, b)| b.contains(&x)).min_by_key(|(_, b)| b.len()).map(|(l, _)| *l)
            })
            .collect();
        let mut inc = vec![vec![]; n];
        for (i, e) in def.edges.iter().enumerate() {
            if let Some((f, t)) = ends(e) {
                let closes = bodies.get(&t).is_some_and(|b| b.contains(&f));
                if !closes {
                    inc[t].push(i);
                }
            }
        }
        // Kahn's algorithm, smallest index first so the order is stable.
        let mut missing: Vec<usize> = inc.iter().map(Vec::len).collect();
        let mut ready: BTreeSet<usize> = (0..n).filter(|i| missing[*i] == 0).collect();
        let mut order = Vec::with_capacity(n);
        while let Some(x) = ready.pop_first() {
            order.push(x);
            for e in &out[x] {
                let Some(t) = index.get(&def.edges[*e].to) else { continue };
                if inc[*t].contains(e) {
                    missing[*t] -= 1;
                    if missing[*t] == 0 {
                        ready.insert(*t);
                    }
                }
            }
        }
        let placed: HashSet<usize> = order.iter().copied().collect();
        let circular = (0..n).filter(|i| !placed.contains(i)).collect();
        Plan { def, index, inc, out, scope, bodies, order, circular }
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }
    pub fn node(&self, i: usize) -> &Node {
        &self.def.nodes[i]
    }
    pub fn edges_in(&self, i: usize) -> impl Iterator<Item = (usize, &str)> {
        self.inc[i].iter().map(|e| (self.index[&self.def.edges[*e].from], self.def.edges[*e].port()))
    }
    pub fn edges_out(&self, i: usize) -> impl Iterator<Item = (&str, usize)> {
        self.out[i]
            .iter()
            .filter_map(|e| Some((self.def.edges[*e].port(), *self.index.get(&self.def.edges[*e].to)?)))
    }
    pub fn scope(&self, i: usize) -> Option<usize> {
        self.scope[i]
    }
    pub fn body(&self, each: usize) -> impl Iterator<Item = usize> + '_ {
        self.bodies.get(&each).into_iter().flatten().copied()
    }
    pub(crate) fn closes_round(&self, from: usize, to: usize) -> bool {
        self.bodies.get(&to).is_some_and(|body| body.contains(&from))
    }
    pub(crate) fn crosses_loop(&self, from: usize, port: &str, to: usize) -> bool {
        if self.node(from).kind == Kind::Each && port == "item" {
            self.scope(to) != Some(from)
        } else {
            !self.closes_round(from, to) && self.scope(from) != self.scope(to)
        }
    }
    /// The loops around a step, outermost first.
    pub fn around(&self, i: usize) -> Vec<usize> {
        let (mut out, mut at) = (vec![], self.scope[i]);
        while let Some(l) = at {
            if out.contains(&l) {
                break;
            }
            out.push(l);
            at = self.scope[l];
        }
        out.reverse();
        out
    }
    /// Steps directly in a scope, in an order where causes come before effects.
    pub fn members(&self, scope: Option<usize>) -> impl Iterator<Item = usize> + '_ {
        self.order.iter().copied().filter(move |i| self.scope[*i] == scope)
    }
    pub fn triggers(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.def.nodes.len()).filter(|i| self.def.nodes[*i].kind == Kind::Trigger)
    }
    /// The last steps of a round: nothing follows them inside the loop.
    pub fn leaves(&self, scope: Option<usize>) -> Vec<usize> {
        self.members(scope)
            .filter(|i| !self.edges_out(*i).any(|(_, t)| self.scope[t] == scope && Some(t) != scope))
            .collect()
    }
    fn walk(&self, from: usize, next: impl Fn(usize) -> Vec<usize>) -> HashSet<usize> {
        let (mut seen, mut todo) = (HashSet::new(), vec![from]);
        while let Some(x) = todo.pop() {
            for y in next(x) {
                if seen.insert(y) {
                    todo.push(y);
                }
            }
        }
        seen
    }
    /// Every step that can come before this one.
    pub fn before(&self, i: usize) -> HashSet<usize> {
        self.walk(i, |x| self.edges_in(x).map(|(f, _)| f).collect())
    }
    /// Every step that can come after this one, including the rest of loops it is in.
    pub fn after(&self, i: usize) -> HashSet<usize> {
        let mut out = self.walk(i, |x| self.edges_out(x).map(|(_, t)| t).collect());
        out.remove(&i);
        out
    }
    /// Successors within the same pass. A loop's body and its closing edges are in another scope.
    pub(crate) fn after_in_scope(&self, i: usize) -> HashSet<usize> {
        let scope = self.scope(i);
        self.walk(i, |x| {
            self.edges_out(x).filter_map(|(_, t)| (self.scope(t) == scope).then_some(t)).collect()
        })
    }
    pub fn reachable(&self) -> HashSet<usize> {
        let mut seen: HashSet<usize> = self.triggers().collect();
        for t in self.triggers().collect::<Vec<_>>() {
            seen.extend(self.after(t));
        }
        seen
    }

    /// Steps that cannot be entered or given a saved result when starting partway through.
    pub(crate) fn paused_paths(&self, trigger: Option<usize>) -> HashSet<usize> {
        let mut blocked = HashSet::new();
        let mut from_start = HashSet::new();
        let mut from_live_start = HashSet::new();
        for &i in &self.order {
            let paused = self.node(i).paused;
            if Some(i) == trigger || self.edges_in(i).any(|(from, _)| from_start.contains(&from)) {
                from_start.insert(i);
            }
            if !paused
                && (Some(i) == trigger || self.edges_in(i).any(|(from, _)| from_live_start.contains(&from)))
            {
                from_live_start.insert(i);
            }
            let mut incoming = self.edges_in(i).peekable();
            if paused
                || (incoming.peek().is_some() && incoming.all(|(from, _)| blocked.contains(&from)))
                || (from_start.contains(&i) && !from_live_start.contains(&i))
            {
                blocked.insert(i);
            }
        }
        blocked
    }

    /// The rule. Given what has happened in one round of `scope`, which steps run and which are
    /// skipped now. A path is dead when the step it comes from was skipped or left another way.
    ///
    /// - `all`: wait until every path in has arrived or died; run if any arrived, else skip.
    /// - `any`: run when the first path arrives; skip when all have died.
    ///
    /// Steps outside `only` do not exist for this run.
    pub fn next(
        &self,
        scope: Option<usize>,
        seen: &HashMap<usize, Seen>,
        only: Option<&HashSet<usize>>,
    ) -> Vec<Next> {
        let mut seen = seen.clone();
        let mut out = Vec::new();
        for i in self.members(scope) {
            if seen.contains_key(&i) || only.is_some_and(|o| !o.contains(&i)) {
                continue;
            }
            if self.node(i).paused {
                out.push(Next::Skip(i));
                seen.insert(i, Seen::Dead);
                continue;
            }
            let (mut open, mut live) = (0, 0);
            for (from, port) in self.edges_in(i) {
                if Some(from) == scope {
                    live += 1; // from the loop itself into a round that has started
                    continue;
                }
                match seen.get(&from) {
                    Some(Seen::Left(p)) if p.iter().any(|x| x == port) => live += 1,
                    Some(Seen::Left(_) | Seen::Dead) => {}
                    _ => open += 1,
                }
            }
            let run = match self.node(i).join() {
                Join::All => (open == 0).then_some(live > 0),
                Join::Any => (live > 0).then_some(true).or((open == 0).then_some(false)),
            };
            match run {
                Some(true) => {
                    out.push(Next::Run(i));
                    seen.insert(i, Seen::Open);
                }
                Some(false) => {
                    out.push(Next::Skip(i));
                    seen.insert(i, Seen::Dead);
                }
                None => {}
            }
        }
        out
    }
    /// Whether nothing in this round is left to do.
    pub fn finished(
        &self,
        scope: Option<usize>,
        seen: &HashMap<usize, Seen>,
        only: Option<&HashSet<usize>>,
    ) -> bool {
        self.members(scope)
            .filter(|i| only.is_none_or(|o| o.contains(i)))
            .all(|i| matches!(seen.get(&i), Some(Seen::Left(_) | Seen::Dead)))
    }

    /// For each step, the sets of choices that lead to it. `None` when there are too many to say.
    /// `[{}]` means it always runs.
    pub fn guards(&self) -> Vec<Option<Vec<Guard>>> {
        let mut g: Vec<Option<Vec<Guard>>> = vec![None; self.def.nodes.len()];
        let many_starts = self.triggers().count() > 1;
        for &i in &self.order {
            let node = self.node(i);
            if node.paused {
                g[i] = Some(vec![]);
                continue;
            }
            if node.kind == Kind::Trigger {
                let mut only = Guard::new();
                if many_starts {
                    only.insert((i, OUT.into()));
                }
                g[i] = Some(vec![only]);
                continue;
            }
            let mut sets: Option<Vec<Guard>> = Some(vec![]);
            for (from, port) in self.edges_in(i) {
                let Some(mine) = &g[from] else {
                    sets = None;
                    break;
                };
                let free = self.choices(from).is_none_or(|c| !c.contains(port));
                for s in mine {
                    let mut s = s.clone();
                    if !free {
                        s.insert((from, port.to_string()));
                    }
                    if let Some(v) = &mut sets {
                        v.push(s);
                    }
                }
            }
            g[i] = sets.map(|s| self.simplify(s)).filter(|s| s.len() <= 64);
        }
        g
    }
    /// The ways out of a step of which only one is taken, if there is a choice.
    fn choices(&self, i: usize) -> Option<BTreeSet<String>> {
        let n = self.node(i);
        if n.kind == Kind::Each {
            return None;
        }
        let p: BTreeSet<String> = ports(n).into_iter().map(|p| p.id).collect();
        (p.len() > 1).then_some(p)
    }
    fn simplify(&self, mut sets: Vec<Guard>) -> Vec<Guard> {
        sets.sort();
        sets.dedup();
        let sets: Vec<Guard> = sets
            .iter()
            .filter(|s| !sets.iter().any(|o| o.len() < s.len() && o.is_subset(s)))
            .cloned()
            .collect();
        if sets.len() > 256 {
            return sets;
        }
        // No guard is a subset of another. To cover a different exit from a
        // step, another path must have just that one extra choice. A path can
        // take only one exit per step and can start at only one trigger.
        fn collect_alternative(s: &Guard, other: &Guard, alternatives: &mut Guard) {
            if other.len() <= s.len() {
                let mut extra = other.difference(s);
                if let Some(choice) = extra.next()
                    && extra.next().is_none()
                {
                    alternatives.insert(choice.clone());
                }
            }
        }
        let mut paths: Vec<_> = sets
            .iter()
            .map(|s| {
                let mut alternatives = s.clone();
                for other in &sets {
                    collect_alternative(s, other, &mut alternatives);
                }
                (s.clone(), alternatives)
            })
            .collect();
        let mut choices = HashMap::new();
        while let Some(merged) = paths.iter().find_map(|(s, alternatives)| {
            s.iter().find_map(|(at, _)| {
                // A trigger's error route can carry both the start and the exit.
                // Dropping both would lose a condition even on the original path.
                if self.node(*at).kind == Kind::Trigger && s.iter().filter(|(n, _)| n == at).count() > 1 {
                    return None;
                }
                let all = choices.entry(*at).or_insert_with(|| {
                    if self.node(*at).kind == Kind::Trigger {
                        self.triggers().map(|t| (t, OUT.to_string())).collect::<Guard>()
                    } else {
                        self.choices(*at).into_iter().flatten().map(|p| (*at, p)).collect()
                    }
                });
                (!all.is_empty() && all.is_subset(alternatives)).then(|| {
                    let mut rest = s.clone();
                    rest.retain(|(n, _)| n != at);
                    rest
                })
            })
        }) {
            // A shorter path covers every answer its supersets covered. Only
            // compare it with the survivors, keeping the same sorted merge order.
            paths.retain(|(s, _)| !merged.is_subset(s));
            let mut alternatives = merged.clone();
            for (s, available) in &mut paths {
                collect_alternative(s, &merged, available);
                collect_alternative(&merged, s, &mut alternatives);
            }
            let index = paths.partition_point(|(s, _)| s < &merged);
            paths.insert(index, (merged, alternatives));
        }
        paths.into_iter().map(|(s, _)| s).collect()
    }
    /// Whether `earlier` has certainly run whenever `later` runs.
    pub fn certain(guards: &[Option<Vec<Guard>>], earlier: usize, later: usize) -> Option<bool> {
        let (e, l) = (guards[earlier].as_ref()?, guards[later].as_ref()?);
        Some(l.iter().all(|t| e.iter().any(|s| s.is_subset(t))))
    }
}
/// Choices that must have gone a certain way: (step, way out).
pub type Guard = BTreeSet<(usize, String)>;

/// Place steps left to right by distance from the start, branches stacked. Used for drafts and by
/// "tidy up" in the editor.
pub fn layout(def: &mut Definition) {
    const DX: f64 = 300.0;
    const DY: f64 = 140.0;
    let plan = Plan::new(def.clone());
    let n = def.nodes.len();
    let mut col = vec![0_usize; n];
    for &i in &plan.order {
        col[i] = plan.edges_in(i).map(|(f, _)| col[f] + 1).max().unwrap_or(0);
        // What follows a loop starts after everything inside it.
        for (f, port) in plan.edges_in(i) {
            if plan.node(f).kind == Kind::Each && port != "item" {
                let inside = plan.body(f).map(|b| col[b]).max().unwrap_or(col[f]);
                col[i] = col[i].max(inside + 1);
            }
        }
    }
    let mut row = vec![0.0_f64; n];
    let mut by_col: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &i in plan.order.iter().chain(&plan.circular) {
        by_col.entry(col[i]).or_default().push(i);
    }
    for members in by_col.values() {
        // Wish: the middle of the steps before it, nudged by which way out leads here.
        let wish = |i: usize| {
            let v: Vec<f64> = plan
                .edges_in(i)
                .map(|(f, port)| {
                    let all = ports(plan.node(f));
                    let at = all.iter().position(|p| p.id == port).unwrap_or(0) as f64;
                    row[f] + (at - (all.len().max(1) as f64 - 1.0) / 2.0)
                })
                .collect();
            if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
        };
        let mut want: Vec<(f64, usize)> = members.iter().map(|i| (wish(*i), *i)).collect();
        want.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut last = f64::NEG_INFINITY;
        let mut put: Vec<(usize, f64)> = Vec::new();
        for (w, i) in want {
            let r = w.max(last + 1.0);
            put.push((i, r));
            last = r;
        }
        for (i, r) in put {
            row[i] = r;
        }
    }
    let top = row.iter().copied().fold(f64::INFINITY, f64::min).min(0.0);
    for (i, node) in def.nodes.iter_mut().enumerate() {
        node.position = crate::def::Position { x: col[i] as f64 * DX, y: (row[i] - top) * DY };
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// `a>b` and `a.port>b`. The kind comes from the first letters of the id.
    pub(crate) fn sketch(edges: &str) -> Definition {
        let mut def = Definition::default();
        let add = |def: &mut Definition, id: &str| {
            if def.node(id).is_none() {
                let kind = match id.trim_end_matches(|c: char| c.is_ascii_digit()) {
                    "start" => "trigger",
                    "if" => "condition",
                    "loop" => "each",
                    "end" => "end",
                    _ => "transform",
                };
                let config = match kind {
                    "trigger" => json!({"on": "manual"}),
                    "condition" => json!({"expression": "true"}),
                    "each" => json!({"items": [1, 2]}),
                    "end" => json!({}),
                    _ => json!({"value": {"from": id}}),
                };
                let node = json!({"id": id, "kind": kind, "title": id, "config": config});
                def.nodes.push(serde_json::from_value(node).unwrap());
            }
        };
        for e in edges.split_whitespace() {
            let (f, t) = e.split_once('>').unwrap();
            let (f, port) = f.split_once('.').map_or((f, None), |(a, p)| (a, Some(p.to_string())));
            add(&mut def, f);
            add(&mut def, t);
            def.edges.push(Edge { from: f.into(), port, to: t.into(), data_type: None });
        }
        def
    }
    fn plan(edges: &str) -> Plan {
        Plan::new(sketch(edges))
    }
    fn names(p: &Plan, it: impl IntoIterator<Item = usize>) -> Vec<String> {
        let mut v: Vec<String> = it.into_iter().map(|i| p.node(i).id.clone()).collect();
        v.sort();
        v
    }
    /// Run everything at once, choosing `ways`, and return what ran in the outer scope.
    fn run(p: &Plan, ways: &[(&str, &str)]) -> Vec<String> {
        let mut seen = HashMap::from([(p.find("start").unwrap(), Seen::Left(vec![OUT.into()]))]);
        let mut ran = vec![];
        loop {
            let next = p.next(None, &seen, None);
            if next.is_empty() {
                break;
            }
            for x in next {
                match x {
                    Next::Run(i) => {
                        let id = p.node(i).id.clone();
                        let w = ways.iter().find(|w| w.0 == id).map_or(OUT, |w| w.1);
                        assert_eq!(seen.insert(i, Seen::Left(vec![w.into()])), None, "{id} ran twice");
                        ran.push(id);
                    }
                    Next::Skip(i) => {
                        seen.insert(i, Seen::Dead);
                    }
                }
            }
        }
        assert!(p.finished(None, &seen, None));
        ran
    }

    #[test]
    fn a_join_waits_for_living_paths_only() {
        let p = plan("start>if if.yes>a if.no>b a>c b>c start>d d>c");
        let mut ran = run(&p, &[("if", "yes")]);
        ran.sort();
        assert_eq!(ran, ["a", "c", "d", "if"]);
        assert_eq!(run(&p, &[("if", "no")]).len(), 4);
        let (c, s) = (p.find("c").unwrap(), p.find("start").unwrap());
        let mut seen = HashMap::from([(s, Seen::Left(vec![OUT.into()]))]);
        for (id, way) in [("if", "yes"), ("a", OUT)] {
            seen.insert(p.find(id).unwrap(), Seen::Left(vec![way.into()]));
        }
        assert!(!p.next(None, &seen, None).contains(&Next::Run(c)), "d is still coming");
        seen.insert(p.find("d").unwrap(), Seen::Left(vec![OUT.into()]));
        assert_eq!(p.next(None, &seen, None), [Next::Skip(p.find("b").unwrap()), Next::Run(c)]);
    }
    #[test]
    fn any_goes_with_the_first_and_only_once() {
        let mut d = sketch("start>a start>b a>c b>c");
        d.nodes.iter_mut().find(|n| n.id == "c").unwrap().join = Some(Join::Any);
        let p = Plan::new(d);
        let mut seen = HashMap::new();
        seen.insert(p.find("start").unwrap(), Seen::Left(vec![OUT.into()]));
        seen.insert(p.find("a").unwrap(), Seen::Left(vec![OUT.into()]));
        seen.insert(p.find("b").unwrap(), Seen::Open);
        assert_eq!(p.next(None, &seen, None), [Next::Run(p.find("c").unwrap())]);
        assert_eq!(run(&p, &[]).iter().filter(|x| *x == "c").count(), 1);
    }
    #[test]
    fn loops_have_insides() {
        let p =
            plan("start>loop1 loop1.item>a a>loop2 loop2.item>b b>loop2 loop2.done>c c>loop1 loop1.done>d");
        assert!(p.circular.is_empty());
        let l1 = p.find("loop1").unwrap();
        let l2 = p.find("loop2").unwrap();
        assert_eq!(names(&p, p.body(l1)), ["a", "b", "c", "loop2"]);
        assert_eq!(names(&p, p.members(Some(l1))), ["a", "c", "loop2"]);
        assert_eq!(names(&p, p.members(Some(l2))), ["b"]);
        assert_eq!(names(&p, p.members(None)), ["d", "loop1", "start"]);
        assert_eq!(names(&p, p.leaves(Some(l1))), ["c"]);
        assert_eq!(names(&p, p.leaves(Some(l2))), ["b"]);
        assert_eq!(p.around(p.find("b").unwrap()), [l1, l2]);
    }
    #[test]
    fn circles_are_found() {
        assert_eq!(
            names(&plan("start>a a>b b>a b>c"), plan("start>a a>b b>a b>c").circular),
            ["a", "b", "c"]
        );
        assert!(!plan("start>loop loop.item>a loop.done>b b>loop").circular.is_empty());
    }
    #[test]
    fn it_knows_what_has_certainly_run() {
        let p = plan("start>if if.yes>a if.yes>a2 if.no>b a>c a2>c b>m c>m m>z start>side");
        let g = p.guards();
        let sure = |e: &str, l: &str| Plan::certain(&g, p.find(e).unwrap(), p.find(l).unwrap()).unwrap();
        assert!(sure("a", "c") && sure("a2", "c"), "both ran if either path got there");
        assert!(!sure("a", "m") && !sure("b", "z"));
        assert!(sure("m", "z") && sure("m", "side"), "yes or no, the merge runs");
    }
    #[test]
    fn partial_paths_cover_an_exit_only_when_the_other_choices_match() {
        let p = plan("start>if1 if1.yes>if2 if1.no>if2 if2.yes>a if2.no>b");
        let first = p.find("if1").unwrap();
        let second = p.find("if2").unwrap();
        let yes = (first, "yes".to_string());
        let no = (first, "no".to_string());
        let next = (second, "yes".to_string());
        let other = (second, "no".to_string());
        let both = Guard::from([yes.clone(), next.clone()]);
        let separate = Guard::from([no.clone(), other.clone()]);
        let paths = vec![separate.clone(), both.clone()];
        assert_eq!(p.simplify(paths.clone()), paths);
        // The shorter path covers the first question's "no" with either answer
        // to the second. Removing the first choice then permits another merge.
        let mut paths = vec![both, Guard::from([no]), Guard::from([yes, other])];
        paths.push(paths[0].clone());
        assert_eq!(p.simplify(paths), vec![Guard::new()]);
    }

    #[test]
    fn all_starts_are_needed_and_a_trigger_error_is_not_an_ordinary_start() {
        let mut d = sketch("start1>a start2>a start3>b a>c b>c start1.error>c");
        d.nodes.iter_mut().find(|n| n.id == "start1").unwrap().on_error = Some(crate::def::OnError::Branch);
        let p = Plan::new(d);
        let guards = p.guards();
        let at = |id| guards[p.find(id).unwrap()].as_ref().unwrap();
        assert_eq!(at("a").len(), 2);
        assert_eq!(at("c"), &[Guard::new()]);
        let error = Guard::from([(0, OUT.into()), (0, "error".into())]);
        let other = [(p.find("start2").unwrap(), OUT.into())].into();
        let last = [(p.find("start3").unwrap(), OUT.into())].into();
        assert_eq!(p.simplify(vec![error, other, last]).len(), 3);
    }

    #[test]
    fn layout_never_overlaps() {
        let mut d = sketch(
            "start>if if.yes>loop loop.item>a a>a2 loop.done>b if.no>c b>d c>d start>e e>d start>f f>d",
        );
        layout(&mut d);
        let mut at: Vec<_> = d.nodes.iter().map(|n| (n.position.x as i64, n.position.y as i64)).collect();
        at.sort();
        for w in at.windows(2) {
            assert!(w[0].0 != w[1].0 || w[1].1 - w[0].1 >= 140, "{at:?}");
        }
        let x = |id: &str| d.node(id).unwrap().position.x;
        assert!(x("b") > x("a2") && x("d") > x("b"));
    }
}
