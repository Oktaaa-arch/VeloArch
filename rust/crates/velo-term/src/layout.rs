#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDir {
    Horizontal, // side-by-side (left | right)
    Vertical,   // stacked (top / bottom)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaneRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl PaneRect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DividerRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone)]
enum PaneNode {
    Leaf(u64),
    Split {
        dir: SplitDir,
        ratio: f32,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
}

#[derive(Debug, Clone)]
pub struct PaneLayout {
    root: PaneNode,
}

impl PaneLayout {
    pub fn single(pane_id: u64) -> Self {
        Self {
            root: PaneNode::Leaf(pane_id),
        }
    }

    pub fn pane_ids(&self) -> Vec<u64> {
        let mut out = Vec::new();
        Self::collect_ids(&self.root, &mut out);
        out
    }

    fn collect_ids(node: &PaneNode, out: &mut Vec<u64>) {
        match node {
            PaneNode::Leaf(id) => out.push(*id),
            PaneNode::Split { first, second, .. } => {
                Self::collect_ids(first, out);
                Self::collect_ids(second, out);
            }
        }
    }

    pub fn split_pane(&mut self, target_id: u64, new_id: u64, dir: SplitDir) -> bool {
        Self::split_node(&mut self.root, target_id, new_id, dir)
    }

    fn split_node(node: &mut PaneNode, target_id: u64, new_id: u64, dir: SplitDir) -> bool {
        match node {
            PaneNode::Leaf(id) if *id == target_id => {
                *node = PaneNode::Split {
                    dir,
                    ratio: 0.5,
                    first: Box::new(PaneNode::Leaf(target_id)),
                    second: Box::new(PaneNode::Leaf(new_id)),
                };
                true
            }
            PaneNode::Leaf(_) => false,
            PaneNode::Split { first, second, .. } => {
                Self::split_node(first, target_id, new_id, dir)
                    || Self::split_node(second, target_id, new_id, dir)
            }
        }
    }

    /// Closes `target_id`. Returns `false` if it was the only remaining pane.
    pub fn close_pane(&mut self, target_id: u64) -> bool {
        if let PaneNode::Leaf(id) = self.root {
            return id != target_id && false;
        }
        Self::remove_node(&mut self.root, target_id)
    }

    fn remove_node(node: &mut PaneNode, target_id: u64) -> bool {
        let replacement = match node {
            PaneNode::Leaf(_) => return false,
            PaneNode::Split { first, second, .. } => {
                if matches!(**first, PaneNode::Leaf(id) if id == target_id) {
                    Some((**second).clone())
                } else if matches!(**second, PaneNode::Leaf(id) if id == target_id) {
                    Some((**first).clone())
                } else if Self::remove_node(first, target_id) {
                    return true;
                } else {
                    return Self::remove_node(second, target_id);
                }
            }
        };
        if let Some(rep) = replacement {
            *node = rep;
            true
        } else {
            false
        }
    }

    pub fn compute_rects(
        &self,
        total_w: f32,
        total_h: f32,
        divider_px: f32,
    ) -> (Vec<(u64, PaneRect)>, Vec<DividerRect>) {
        let mut panes = Vec::new();
        let mut dividers = Vec::new();
        Self::layout_node(
            &self.root,
            PaneRect {
                x: 0.0,
                y: 0.0,
                w: total_w.max(0.0),
                h: total_h.max(0.0),
            },
            divider_px.max(0.0),
            &mut panes,
            &mut dividers,
        );
        (panes, dividers)
    }

    fn layout_node(
        node: &PaneNode,
        rect: PaneRect,
        divider_px: f32,
        panes: &mut Vec<(u64, PaneRect)>,
        dividers: &mut Vec<DividerRect>,
    ) {
        match node {
            PaneNode::Leaf(id) => panes.push((*id, rect)),
            PaneNode::Split {
                dir,
                ratio,
                first,
                second,
            } => {
                let r = ratio.clamp(0.15, 0.85);
                match dir {
                    SplitDir::Horizontal => {
                        let avail = (rect.w - divider_px).max(0.0);
                        let w1 = (avail * r).floor();
                        let w2 = (avail - w1).max(0.0);
                        dividers.push(DividerRect {
                            x: rect.x + w1,
                            y: rect.y,
                            w: divider_px,
                            h: rect.h,
                        });
                        Self::layout_node(
                            first,
                            PaneRect {
                                x: rect.x,
                                y: rect.y,
                                w: w1,
                                h: rect.h,
                            },
                            divider_px,
                            panes,
                            dividers,
                        );
                        Self::layout_node(
                            second,
                            PaneRect {
                                x: rect.x + w1 + divider_px,
                                y: rect.y,
                                w: w2,
                                h: rect.h,
                            },
                            divider_px,
                            panes,
                            dividers,
                        );
                    }
                    SplitDir::Vertical => {
                        let avail = (rect.h - divider_px).max(0.0);
                        let h1 = (avail * r).floor();
                        let h2 = (avail - h1).max(0.0);
                        dividers.push(DividerRect {
                            x: rect.x,
                            y: rect.y + h1,
                            w: rect.w,
                            h: divider_px,
                        });
                        Self::layout_node(
                            first,
                            PaneRect {
                                x: rect.x,
                                y: rect.y,
                                w: rect.w,
                                h: h1,
                            },
                            divider_px,
                            panes,
                            dividers,
                        );
                        Self::layout_node(
                            second,
                            PaneRect {
                                x: rect.x,
                                y: rect.y + h1 + divider_px,
                                w: rect.w,
                                h: h2,
                            },
                            divider_px,
                            panes,
                            dividers,
                        );
                    }
                }
            }
        }
    }

    pub fn pane_at(&self, total_w: f32, total_h: f32, divider_px: f32, x: f32, y: f32) -> Option<u64> {
        let (rects, _) = self.compute_rects(total_w, total_h, divider_px);
        rects.into_iter().find(|(_, r)| r.contains(x, y)).map(|(id, _)| id)
    }
}
