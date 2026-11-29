//! Several photos selected at once in the filmstrip, as in Lightroom and
//! Explorer: Ctrl+click adds or removes a photo, Shift+click selects the run
//! from the last clicked photo. The app's current photo stays the active one
//! (the one shown and rated); the others are selected beside it.
//!
//! A single selection is stored as an empty set, so the usual case costs
//! nothing and the current photo alone needs no bookkeeping here.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Selection {
    /// Every selected photo, the active one included; empty when only the
    /// active photo is selected.
    paths: HashSet<PathBuf>,
    /// Where a Shift+click range starts: the photo clicked last without Shift.
    anchor: Option<PathBuf>,
}

/// The modifier keys held during a click.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Click {
    pub ctrl: bool,
    pub shift: bool,
}

impl Selection {
    /// More than the active photo is selected.
    pub fn is_multiple(&self) -> bool {
        self.paths.len() > 1
    }
    /// `path` is one of several selected photos.
    pub fn contains(&self, path: &Path) -> bool {
        self.paths.contains(path)
    }
    /// Back to the active photo alone.
    pub fn clear(&mut self) {
        self.paths.clear();
        self.anchor = None;
    }
    /// The selected photos in the filmstrip's order; the active photo alone
    /// when nothing else is selected.
    pub fn selected(&self, visible: &[PathBuf], current: Option<&PathBuf>) -> Vec<PathBuf> {
        if self.is_multiple() {
            visible.iter().filter(|p| self.paths.contains(*p)).cloned().collect()
        } else {
            current.cloned().into_iter().collect()
        }
    }
    /// A click on `clicked`. Returns the photo that becomes active.
    pub fn click(&mut self, visible: &[PathBuf], current: Option<&PathBuf>, clicked: &Path, click: Click) -> PathBuf {
        let clicked = clicked.to_path_buf();
        let active = if click.shift {
            let anchor = self.anchor.clone().or_else(|| current.cloned()).unwrap_or_else(|| clicked.clone());
            let range = range(visible, &anchor, &clicked);
            if click.ctrl {
                self.seed(current);
                self.paths.extend(range);
            } else {
                self.paths = range.into_iter().collect();
            }
            self.anchor = Some(anchor);
            clicked
        } else if click.ctrl {
            self.seed(current);
            self.anchor = Some(clicked.clone());
            if !self.paths.contains(&clicked) {
                self.paths.insert(clicked.clone());
                clicked
            } else if self.paths.len() == 1 {
                // The last selected photo stays selected.
                clicked
            } else {
                self.paths.remove(&clicked);
                match current {
                    // Removing the active photo makes its nearest selected
                    // neighbor active.
                    Some(current) if *current == clicked => self.nearest(visible, &clicked),
                    Some(current) => current.clone(),
                    None => self.nearest(visible, &clicked),
                }
            }
        } else {
            self.paths.clear();
            self.anchor = Some(clicked.clone());
            clicked
        };
        self.paths.insert(active.clone());
        self.collapse();
        active
    }
    /// A right-click: inside the selection it keeps the selection, as in
    /// Explorer; elsewhere it selects that photo alone. Returns the active photo.
    pub fn secondary_click(&mut self, current: Option<&PathBuf>, clicked: &Path) -> PathBuf {
        if self.contains(clicked) {
            return current.filter(|c| self.contains(c)).cloned().unwrap_or_else(|| clicked.to_path_buf());
        }
        self.paths.clear();
        self.anchor = Some(clicked.to_path_buf());
        clicked.to_path_buf()
    }
    /// Select every shown photo (Ctrl+A).
    pub fn select_all(&mut self, visible: &[PathBuf]) {
        self.paths = visible.iter().cloned().collect();
        self.collapse();
    }
    /// Keep only photos that are still shown (after filtering, moving, or
    /// opening another folder).
    pub fn retain(&mut self, visible: &[PathBuf]) {
        if self.paths.is_empty() && self.anchor.is_none() {
            return;
        }
        let shown: HashSet<&PathBuf> = visible.iter().collect();
        self.paths.retain(|p| shown.contains(p));
        if self.anchor.as_ref().is_some_and(|a| !shown.contains(a)) {
            self.anchor = None;
        }
        self.collapse();
    }
    /// The active photo alone is stored as no selection.
    fn collapse(&mut self) {
        if self.paths.len() <= 1 {
            self.paths.clear();
        }
    }
    /// A single selection becomes an explicit one before Ctrl adds to it.
    fn seed(&mut self, current: Option<&PathBuf>) {
        if self.paths.is_empty() {
            self.paths.extend(current.cloned());
        }
    }
    /// The selected photo closest to `from` in the filmstrip, after it first.
    fn nearest(&self, visible: &[PathBuf], from: &Path) -> PathBuf {
        let at = visible.iter().position(|p| p == from).unwrap_or(0);
        visible[at..]
            .iter()
            .chain(visible[..at].iter().rev())
            .find(|p| self.paths.contains(*p))
            .cloned()
            .or_else(|| self.paths.iter().next().cloned())
            .unwrap_or_else(|| from.to_path_buf())
    }
}

/// The shown photos from `a` to `b`, both included, in either direction.
fn range(visible: &[PathBuf], a: &Path, b: &Path) -> Vec<PathBuf> {
    let (Some(i), Some(j)) = (visible.iter().position(|p| p == a), visible.iter().position(|p| p == b)) else {
        return vec![b.to_path_buf()];
    };
    visible[i.min(j)..=i.max(j)].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photos() -> Vec<PathBuf> {
        (0..6).map(|i| PathBuf::from(format!("p{i}.jpg"))).collect()
    }
    const PLAIN: Click = Click { ctrl: false, shift: false };
    const CTRL: Click = Click { ctrl: true, shift: false };
    const SHIFT: Click = Click { ctrl: false, shift: true };
    const BOTH: Click = Click { ctrl: true, shift: true };

    #[test]
    fn ctrl_adds_and_removes_and_keeps_one() {
        let v = photos();
        let mut s = Selection::default();
        let mut current = s.click(&v, None, &v[1], PLAIN);
        assert_eq!(current, v[1]);
        assert!(!s.is_multiple());
        current = s.click(&v, Some(&current), &v[3], CTRL);
        assert_eq!(current, v[3], "an added photo becomes active");
        assert_eq!(s.selected(&v, Some(&current)), vec![v[1].clone(), v[3].clone()]);
        // Removing the active photo hands activity to the nearest selected one.
        current = s.click(&v, Some(&current), &v[3], CTRL);
        assert_eq!(current, v[1]);
        assert!(!s.is_multiple(), "one photo left is a single selection");
        // The last photo cannot be deselected.
        current = s.click(&v, Some(&current), &v[1], CTRL);
        assert_eq!(current, v[1]);
        assert_eq!(s.selected(&v, Some(&current)), vec![v[1].clone()]);
    }

    #[test]
    fn ctrl_removing_another_photo_keeps_the_active_one() {
        let v = photos();
        let mut s = Selection::default();
        let mut current = s.click(&v, None, &v[0], PLAIN);
        current = s.click(&v, Some(&current), &v[2], CTRL);
        current = s.click(&v, Some(&current), &v[4], CTRL);
        current = s.click(&v, Some(&current), &v[0], CTRL);
        assert_eq!(current, v[4]);
        assert_eq!(s.selected(&v, Some(&current)), vec![v[2].clone(), v[4].clone()]);
    }

    #[test]
    fn shift_selects_a_run_from_the_anchor_in_both_directions() {
        let v = photos();
        let mut s = Selection::default();
        let mut current = s.click(&v, None, &v[2], PLAIN);
        current = s.click(&v, Some(&current), &v[4], SHIFT);
        assert_eq!(current, v[4]);
        assert_eq!(s.selected(&v, Some(&current)), v[2..=4].to_vec());
        // A second Shift+click starts from the same anchor and replaces the run.
        current = s.click(&v, Some(&current), &v[0], SHIFT);
        assert_eq!(s.selected(&v, Some(&current)), v[0..=2].to_vec());
        // Ctrl+Shift adds a run to what is selected.
        current = s.click(&v, Some(&current), &v[5], CTRL);
        current = s.click(&v, Some(&current), &v[4], BOTH);
        assert_eq!(s.selected(&v, Some(&current)), [&v[0..=2], &v[4..=5]].concat());
        // A plain click goes back to one photo.
        current = s.click(&v, Some(&current), &v[3], PLAIN);
        assert_eq!(s.selected(&v, Some(&current)), vec![v[3].clone()]);
    }

    #[test]
    fn shift_without_an_anchor_starts_at_the_current_photo() {
        let v = photos();
        let mut s = Selection::default();
        let current = s.click(&v, Some(&v[1]), &v[3], SHIFT);
        assert_eq!(s.selected(&v, Some(&current)), v[1..=3].to_vec());
    }

    #[test]
    fn right_click_keeps_a_selection_it_lands_in() {
        let v = photos();
        let mut s = Selection::default();
        let mut current = s.click(&v, None, &v[1], PLAIN);
        current = s.click(&v, Some(&current), &v[3], SHIFT);
        assert_eq!(s.secondary_click(Some(&current), &v[2]), v[3]);
        assert_eq!(s.selected(&v, Some(&current)).len(), 3);
        current = s.secondary_click(Some(&current), &v[5]);
        assert_eq!(current, v[5]);
        assert_eq!(s.selected(&v, Some(&current)), vec![v[5].clone()]);
    }

    #[test]
    fn select_all_and_retain_follow_the_shown_photos() {
        let v = photos();
        let mut s = Selection::default();
        s.select_all(&v);
        assert_eq!(s.selected(&v, Some(&v[0])), v);
        let shown = vec![v[1].clone(), v[4].clone()];
        s.retain(&shown);
        assert_eq!(s.selected(&shown, Some(&v[1])), shown);
        s.retain(&[v[4].clone()]);
        assert!(!s.is_multiple());
        // One photo can never be "selected all".
        s.select_all(&[v[0].clone()]);
        assert!(!s.is_multiple());
    }
}
