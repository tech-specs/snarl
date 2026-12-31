// Evaluation engine: incremental, in topological order (Kahn's algorithm).
//
// Works on plain nodes and wires, so it has no UI dependency.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt;

use crate::node::{NodeKey, NodeKind, Value, Wire};

#[derive(Clone, Debug, PartialEq)]
pub enum EvalError {
    MissingInput(usize),
    /// The node still needs a choice from the user.
    MissingSetting(&'static str),
    /// A connected source has no value; the cause is shown on that node.
    Upstream,
    Failed(String),
    /// The node is on a cycle or downstream of one.
    Cycle,
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EvalError::MissingInput(i) => write!(f, "input {} is not connected", i + 1),
            EvalError::MissingSetting(what) => f.write_str(what),
            EvalError::Upstream => f.write_str("upstream node has an error"),
            EvalError::Failed(message) => f.write_str(message),
            EvalError::Cycle => f.write_str("blocked by a cycle"),
        }
    }
}

pub type Results = HashMap<NodeKey, Result<Value, EvalError>>;

#[derive(Default)]
pub struct Evaluator {
    dirty: HashSet<NodeKey>,
    results: Results,
}

impl Evaluator {
    pub fn results(&self) -> &Results {
        &self.results
    }

    pub fn mark_dirty(&mut self, key: NodeKey) {
        self.dirty.insert(key);
    }

    pub fn is_dirty(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// Drops all state of a removed node.
    pub fn forget(&mut self, key: NodeKey) {
        self.dirty.remove(&key);
        self.results.remove(&key);
    }

    /// Recomputes dirty nodes and whatever depends on a result that changed.
    pub fn evaluate(&mut self, nodes: &BTreeMap<NodeKey, &NodeKind>, wires: &[Wire]) {
        let mut sources: HashMap<(NodeKey, usize), NodeKey> = HashMap::new();
        let mut targets: HashMap<NodeKey, Vec<NodeKey>> = HashMap::new();
        let mut in_degree: BTreeMap<NodeKey, usize> = nodes.keys().map(|k| (*k, 0)).collect();
        for wire in wires {
            sources.insert((wire.to, wire.input), wire.from);
            targets.entry(wire.from).or_default().push(wire.to);
            *in_degree.entry(wire.to).or_default() += 1;
        }

        let mut queue: VecDeque<NodeKey> = in_degree
            .iter()
            .filter(|(_, degree)| **degree == 0)
            .map(|(key, _)| *key)
            .collect();
        let mut changed: HashSet<NodeKey> = HashSet::new();

        while let Some(key) = queue.pop_front() {
            in_degree.remove(&key);
            for target in targets.get(&key).into_iter().flatten() {
                if let Some(degree) = in_degree.get_mut(target) {
                    *degree -= 1;
                    if *degree == 0 {
                        queue.push_back(*target);
                    }
                }
            }

            let Some(kind) = nodes.get(&key) else {
                continue;
            };
            let inputs: Vec<Option<NodeKey>> = (0..kind.input_types().len())
                .map(|port| sources.get(&(key, port)).copied())
                .collect();
            let stale = self.dirty.contains(&key)
                || inputs.iter().flatten().any(|src| changed.contains(src));
            if stale {
                let result = self.compute(kind, &inputs);
                // An unchanged result stops the recomputation here.
                if self.results.get(&key) != Some(&result) {
                    self.results.insert(key, result);
                    changed.insert(key);
                }
            }
        }

        // The document rejects cycles; if one appears anyway, only the nodes
        // it blocks are affected.
        for key in in_degree.into_keys() {
            self.results.insert(key, Err(EvalError::Cycle));
        }
        self.dirty.clear();
    }

    fn compute(&self, kind: &NodeKind, inputs: &[Option<NodeKey>]) -> Result<Value, EvalError> {
        let mut values = Vec::with_capacity(inputs.len());
        for (port, source) in inputs.iter().enumerate() {
            values.push(match source {
                Some(source) => match self.results.get(source) {
                    Some(Ok(value)) => Some(value),
                    _ => return Err(EvalError::Upstream),
                },
                None if kind.is_optional(port) => None,
                None => return Err(EvalError::MissingInput(port)),
            });
        }
        if let Some(what) = kind.missing_setting() {
            return Err(EvalError::MissingSetting(what));
        }
        kind.evaluate(&values).map_err(EvalError::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycle_only_blocks_its_own_nodes() {
        let text = NodeKind::TextInput {
            value: "free".into(),
        };
        let upper = NodeKind::Uppercase;
        let nodes = BTreeMap::from([
            (NodeKey(0), &upper),
            (NodeKey(1), &upper),
            (NodeKey(2), &text),
        ]);
        let wire = |from, to| Wire {
            from: NodeKey(from),
            output: 0,
            to: NodeKey(to),
            input: 0,
        };
        let mut eval = Evaluator::default();
        nodes.keys().for_each(|k| eval.mark_dirty(*k));
        eval.evaluate(&nodes, &[wire(0, 1), wire(1, 0)]);
        assert_eq!(eval.results()[&NodeKey(0)], Err(EvalError::Cycle));
        assert_eq!(eval.results()[&NodeKey(2)], Ok(Value::Text("free".into())));

        // Breaking the cycle recovers both nodes from the one dirty mark.
        eval.mark_dirty(NodeKey(0));
        eval.evaluate(&nodes, &[wire(0, 1)]);
        assert_eq!(eval.results()[&NodeKey(0)], Err(EvalError::MissingInput(0)));
        assert_eq!(eval.results()[&NodeKey(1)], Err(EvalError::Upstream));
    }
}
