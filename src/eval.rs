// Evaluation engine: topological sort and dirty caching.
//
// Graph structure is provided by egui-snarl (Zakarum).
// Topological ordering uses a standard Kahn's algorithm implementation.

use std::collections::{HashMap, HashSet, VecDeque};

use egui_snarl::{NodeId, Snarl};

use crate::node::{NodeInstance, Value};

#[derive(Debug)]
pub struct CycleError;

#[derive(Default)]
pub struct EvalState {
    pub dirty: HashSet<NodeId>,
    pub cache: HashMap<NodeId, Value>,
}

impl EvalState {
    pub fn mark_all_dirty(&mut self, snarl: &Snarl<NodeInstance>) {
        for (id, _) in snarl.nodes_ids_data() {
            self.dirty.insert(id);
        }
    }

    pub fn mark_dirty(&mut self, id: NodeId) {
        self.dirty.insert(id);
    }

    /// Kahn's algorithm topological sort. Returns nodes in evaluation order.
    pub fn topological_sort(snarl: &Snarl<NodeInstance>) -> Result<Vec<NodeId>, CycleError> {
        let mut in_degree: HashMap<NodeId, usize> = HashMap::new();
        let mut adj: HashMap<NodeId, Vec<NodeId>> = HashMap::new();

        for (id, _) in snarl.nodes_ids_data() {
            in_degree.entry(id).or_insert(0);
            adj.entry(id).or_default();
        }

        // Build edges from wires (output node -> input node)
        for wire in snarl.wires() {
            let from = wire.output.node;
            let to = wire.input.node;
            adj.entry(from).or_default().push(to);
            *in_degree.entry(to).or_insert(0) += 1;
        }

        let mut queue: VecDeque<NodeId> = in_degree
            .iter()
            .filter(|(_, deg)| **deg == 0)
            .map(|(id, _)| *id)
            .collect();

        let mut order = Vec::new();
        while let Some(n) = queue.pop_front() {
            order.push(n);
            if let Some(neighbors) = adj.get(&n) {
                for &m in neighbors {
                    if let Some(deg) = in_degree.get_mut(&m) {
                        *deg -= 1;
                        if *deg == 0 {
                            queue.push_back(m);
                        }
                    }
                }
            }
        }

        if order.len() != in_degree.len() {
            return Err(CycleError);
        }
        Ok(order)
    }

    pub fn evaluate(&mut self, snarl: &Snarl<NodeInstance>) -> Result<(), CycleError> {
        let order = Self::topological_sort(snarl)?;
        for id in order {
            if !self.dirty.contains(&id) && self.cache.contains_key(&id) {
                continue;
            }
            if let Some(node) = snarl.get_node(id) {
                if node.bypassed {
                    // Pass through first input if any
                    // (simplified: just clear cache)
                    self.cache.remove(&id);
                    continue;
                }
                let mut inputs = Vec::new();
                // Collect input values from connected outputs
                for wire in snarl.wires() {
                    if wire.input.node == id {
                        if let Some(val) = self.cache.get(&wire.output.node) {
                            inputs.push(val.clone());
                        }
                    }
                }
                match node.kind.evaluate(&inputs) {
                    Ok(v) => {
                        self.cache.insert(id, v);
                    }
                    Err(_) => {
                        self.cache.remove(&id);
                    }
                }
            }
            self.dirty.remove(&id);
        }
        Ok(())
    }
}
