use super::{CheckedTeamTarget, Dir, FolderUsageDisk, Observations, State};

/// Index the original and physical names of missing leaves. Edges borrow
/// their full common prefix and branch on one byte, so matching receipts
/// takes one pass with no filesystem queries or scan per missing name.
pub(super) struct IndependentAbsences<'a> {
    nodes: Vec<Node<'a>>,
}

struct Node<'a> {
    prefix: &'a [u8],
    children: Vec<usize>,
    absence: Option<Absence>,
    prior: PriorCheckout,
}

struct Absence {
    physical: usize,
    device: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PriorCheckout {
    Unrecorded,
    OnDevice(u64),
    Conflicting,
}

impl<'a> IndependentAbsences<'a> {
    pub(super) fn new(
        state: &State,
        target: &CheckedTeamTarget,
        disk: &'a FolderUsageDisk,
        inspection: &Observations,
    ) -> Self {
        let mut names = Self { nodes: Vec::new() };
        for (path, observed) in &disk.missing {
            if target.overlaps_path(path) || target.overlaps_path(&observed.path) {
                continue;
            }
            if names.nodes.is_empty() {
                names.push(&[]);
            }
            let original = names.insert(path);
            let physical = names.insert(&observed.path);
            names.nodes[original].absence = Some(Absence {
                physical,
                device: observed.device,
            });
        }
        if names.nodes.is_empty() {
            return names;
        }

        let selected = inspection.selected.last().expect("checked target").key;
        let linked = inspection
            .linked_ids
            .get(target.checkout_root())
            .map(|id| (id.checkout.device, id.checkout.inode));
        for receipt in &state.receipts {
            let ticket = &receipt.ticket;
            let (Some(plan), Some(birth)) = (&ticket.plan, &ticket.birth) else {
                continue;
            };
            let destination = names.find(&plan.destination);
            if let Some(node) = destination {
                let key = (birth.checkout.device, birth.checkout.inode);
                let expected = PriorCheckout::OnDevice(key.0);
                let prior = &mut names.nodes[node].prior;
                *prior = if selected == key
                    || linked == Some(key)
                    || (*prior != PriorCheckout::Unrecorded && *prior != expected)
                {
                    PriorCheckout::Conflicting
                } else {
                    expected
                };
                // The old canonical name must not now lead somewhere else.
                names.require_destination(node, destination);
            }
            if let Some(node) = names.find(&ticket.path) {
                names.require_destination(node, destination);
            }
        }
        names
    }

    fn require_destination(&mut self, node: usize, destination: Option<usize>) {
        let absence = &mut self.nodes[node].absence;
        if absence
            .as_ref()
            .is_some_and(|entry| Some(entry.physical) != destination)
        {
            *absence = None;
        }
    }

    pub(super) fn contains(&self, path: &Dir) -> bool {
        self.find(path)
            .and_then(|node| self.nodes[node].absence.as_ref())
            .is_some_and(|absent| {
                matches!(self.nodes[absent.physical].prior, PriorCheckout::Unrecorded)
                    || self.nodes[absent.physical].prior == PriorCheckout::OnDevice(absent.device)
            })
    }

    fn push(&mut self, prefix: &'a [u8]) -> usize {
        let node = self.nodes.len();
        self.nodes.push(Node {
            prefix,
            children: Vec::new(),
            absence: None,
            prior: PriorCheckout::Unrecorded,
        });
        node
    }

    fn child(&self, node: usize, first: u8) -> Option<(usize, usize)> {
        self.nodes[node]
            .children
            .iter()
            .copied()
            .enumerate()
            .find(|&(_, child)| self.nodes[child].prefix[0] == first)
    }

    fn find(&self, path: &Dir) -> Option<usize> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut node = 0;
        let mut tail = path.as_str().as_bytes();
        while let Some(&first) = tail.first() {
            let (_, child) = self.child(node, first)?;
            tail = tail.strip_prefix(self.nodes[child].prefix)?;
            node = child;
        }
        Some(node)
    }

    fn insert(&mut self, path: &'a Dir) -> usize {
        let mut node = 0;
        let mut tail = path.as_str().as_bytes();
        while let Some(&first) = tail.first() {
            let Some((edge, child)) = self.child(node, first) else {
                let leaf = self.push(tail);
                self.nodes[node].children.push(leaf);
                return leaf;
            };
            let prefix = self.nodes[child].prefix;
            let shared = prefix.iter().zip(tail).take_while(|(a, b)| a == b).count();
            if shared < prefix.len() {
                let branch = self.push(&prefix[..shared]);
                self.nodes[node].children[edge] = branch;
                self.nodes[child].prefix = &prefix[shared..];
                self.nodes[branch].children.push(child);
                node = branch;
            } else {
                node = child;
            }
            tail = &tail[shared..];
        }
        node
    }
}
