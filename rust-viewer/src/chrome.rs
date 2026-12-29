//! Responsive sizing and visibility policy for the floating photo controls.
//! This module has no GUI dependencies, so timing and viewport behavior can be
//! verified without a window, a mouse, or wall-clock sleeps.

/// Time allowed to move from the photo or a dismissed menu back to the controls.
pub const HIDE_GRACE_SECONDS: f64 = 1.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IslandLayout {
    pub width: f32,
    pub filename_width: f32,
    pub metadata_width: f32,
    pub show_filename: bool,
    pub show_metadata: bool,
    pub show_zoom_steps: bool,
    pub show_rotate: bool,
    pub show_info: bool,
}

impl IslandLayout {
    /// `available_width` is the photo viewport width in egui logical points.
    /// Side information is progressively removed before the essential controls.
    pub fn for_width(available_width: f32) -> Self {
        let available = if available_width.is_finite() {
            available_width.max(0.0)
        } else {
            0.0
        };
        let mut layout = if available < 1000.0 {
            Self {
                width: 610.0,
                filename_width: 0.0,
                metadata_width: 0.0,
                show_filename: false,
                show_metadata: false,
                show_zoom_steps: false,
                show_rotate: false,
                show_info: false,
            }
        } else if available < 1440.0 {
            Self {
                width: 850.0,
                filename_width: 140.0,
                metadata_width: 0.0,
                show_filename: true,
                show_metadata: false,
                show_zoom_steps: true,
                show_rotate: true,
                show_info: true,
            }
        } else {
            Self {
                width: 1080.0,
                filename_width: 220.0,
                metadata_width: 100.0,
                show_filename: true,
                show_metadata: true,
                show_zoom_steps: true,
                show_rotate: true,
                show_info: true,
            }
        };
        // Keep visible space around the island rather than recreating a full bar.
        // A viewport narrower than the application's minimum still never overflows.
        layout.width = layout.width.min((available - 32.0).max(0.0));
        layout
    }
}

#[derive(Clone, Debug, Default)]
pub struct ChromeVisibility {
    visible_until: Option<f64>,
    previously_held: bool,
}

impl ChromeVisibility {
    /// Explicitly reveal the controls, for example after a command requests it.
    pub fn reveal(&mut self, now: f64) {
        if now.is_finite() {
            self.visible_until = Some(now + HIDE_GRACE_SECONDS);
        }
    }

    /// Clear retained visibility when the user explicitly hides the controls.
    pub fn hide(&mut self) {
        self.visible_until = None;
        self.previously_held = false;
    }

    /// Return whether the island should be painted on the current frame.
    ///
    /// `interacting` includes hovering the island or dragging one of its controls;
    /// it is intentionally independent of the narrow top-edge reveal region.
    /// Open menus and dialogs retain the island even if the pointer leaves it.
    /// Leaving any retention reason starts a full grace period at that frame.
    pub fn show(
        &mut self,
        pinned: bool,
        now: f64,
        at_top: bool,
        interacting: bool,
        popup_open: bool,
        dialog_open: bool,
    ) -> bool {
        let held = pinned || at_top || interacting || popup_open || dialog_open;
        if held {
            self.reveal(now);
            self.previously_held = true;
            return true;
        }
        if self.previously_held {
            self.reveal(now);
        }
        self.previously_held = false;
        self.visible_until
            .is_some_and(|until| now.is_finite() && now < until)
    }

    /// In how many seconds the island goes away by itself, if it is going to.
    pub fn hides_in(&self, now: f64) -> Option<f64> {
        let left = self.visible_until? - now;
        (!self.previously_held && left > 0.0 && left.is_finite()).then_some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visible(chrome: &mut ChromeVisibility, now: f64) -> bool {
        chrome.show(false, now, false, false, false, false)
    }

    #[test]
    fn hidden_preference_does_not_flash_the_island_on_first_frame() {
        let mut chrome = ChromeVisibility::default();
        assert!(!visible(&mut chrome, 0.0));
        assert!(!visible(&mut chrome, 800.0));
    }

    #[test]
    fn top_edge_reveals_and_leaving_it_allows_time_to_reach_the_island() {
        let mut chrome = ChromeVisibility::default();
        assert!(chrome.show(false, 10.0, true, false, false, false));
        assert!(visible(&mut chrome, 10.2));
        assert!(visible(&mut chrome, 11.3));
        assert!(!visible(&mut chrome, 11.5));
    }

    #[test]
    fn hovering_or_dragging_controls_retains_them_below_the_top_edge() {
        let mut chrome = ChromeVisibility::default();
        assert!(chrome.show(false, 2.0, true, false, false, false));
        assert!(chrome.show(false, 9.0, false, true, false, false));
        assert!(chrome.show(false, 90.0, false, true, false, false));
        assert!(visible(&mut chrome, 90.1));
        assert!(!visible(&mut chrome, 91.4));
    }

    #[test]
    fn popup_does_not_disappear_when_the_pointer_leaves_the_top_region() {
        let mut chrome = ChromeVisibility::default();
        assert!(chrome.show(false, 1.0, true, false, false, false));
        assert!(chrome.show(false, 2.0, false, false, true, false));
        assert!(chrome.show(false, 120.0, false, false, true, false));
        // Dismissing a menu starts its own grace period, even after a paused frame.
        assert!(visible(&mut chrome, 200.0));
        assert!(visible(&mut chrome, 201.1));
        assert!(!visible(&mut chrome, 201.3));
    }

    #[test]
    fn dialogs_and_pinned_preference_retain_the_island_without_a_pointer() {
        let mut chrome = ChromeVisibility::default();
        assert!(chrome.show(false, 50.0, false, false, false, true));
        assert!(chrome.show(false, 500.0, false, false, false, true));
        assert!(chrome.show(true, 1000.0, false, false, false, false));
        assert!(chrome.show(true, 5000.0, false, false, false, false));
        chrome.hide();
        assert!(!visible(&mut chrome, 5000.1));
    }

    #[test]
    fn explicit_reveal_has_a_bounded_lifetime_and_invalid_time_cannot_poison_it() {
        let mut chrome = ChromeVisibility::default();
        chrome.reveal(5.0);
        assert!(visible(&mut chrome, 5.5));
        chrome.reveal(f64::NAN);
        assert!(!visible(&mut chrome, 6.3));
        assert!(!visible(&mut chrome, f64::NAN));
    }

    #[test]
    fn layout_progressively_adds_details_instead_of_stretching_to_full_width() {
        let compact = IslandLayout::for_width(960.0);
        let normal = IslandLayout::for_width(1280.0);
        let wide = IslandLayout::for_width(1920.0);
        assert!(!compact.show_filename && !compact.show_metadata && !compact.show_zoom_steps);
        assert!(
            normal.show_filename
                && normal.show_zoom_steps
                && normal.show_rotate
                && normal.show_info
        );
        assert!(!normal.show_metadata);
        assert!(wide.show_filename && wide.show_metadata);
        assert!(compact.width < normal.width && normal.width < wide.width);
        assert!(normal.filename_width > 0.0 && wide.filename_width > normal.filename_width);
        assert!(wide.metadata_width > 0.0);
        assert!(wide.width <= 1120.0);
        assert_eq!(IslandLayout::for_width(3840.0).width, wide.width);
    }

    #[test]
    fn layout_stays_inside_the_viewport_at_tiers_and_tiny_sizes() {
        for available in [
            0.0_f32, 100.0, 480.0, 640.0, 720.0, 960.0, 999.9, 1000.0, 1439.9, 1440.0, 1920.0,
            4096.0,
        ] {
            let layout = IslandLayout::for_width(available);
            assert!(layout.width >= 0.0);
            assert!(layout.width <= (available - 32.0).max(0.0));
            assert_eq!(layout.show_filename, layout.filename_width > 0.0);
            assert_eq!(layout.show_metadata, layout.metadata_width > 0.0);
        }
        assert_eq!(IslandLayout::for_width(-1.0).width, 0.0);
        assert_eq!(IslandLayout::for_width(f32::NAN).width, 0.0);
    }
}
