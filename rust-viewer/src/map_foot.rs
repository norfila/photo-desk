//! What stands at the map's lower edge: how many photos are on it, in the
//! left corner, and whose map it is, in the right one. Where both fit they
//! stand beside each other, else the count stands above the credit. The maps'
//! licenses want the credit to be readable: nothing covers it or cuts it off,
//! and on a narrow map it takes as many lines as it needs.

use super::*;

/// How far the count and the credit keep from the map's edges.
const COUNT_MARGIN: f32 = 12.;
const CREDIT_MARGIN: f32 = 4.;
/// Around the credit's text.
const CREDIT_PADDING: Vec2 = egui::vec2(5., 2.);
/// Free between the two, at least.
const APART: f32 = 8.;
/// Between the texts of the count, and the height of a line of it.
const GAP: f32 = 6.;
const LINE: f32 = 28.;

pub(super) struct MapFoot {
    count: Option<Count>,
    credit: Arc<egui::Galley>,
    pub credit_rect: Rect,
    /// Where the map shows its photos when it is fitted to them: everywhere,
    /// or above the two where they reach higher than usual.
    pub clear: Rect,
}
/// How many photos are on the map and how many have no position yet, with
/// the button that places those.
struct Count {
    on_map: Arc<egui::Galley>,
    unplaced: Option<Arc<egui::Galley>>,
    lines: Lines,
    /// Beside the credit, not above it.
    beside: bool,
    rect: Rect,
}
/// All in one line; or on a narrow map the photos without a position under
/// the others, and on a very narrow one the button under those.
#[derive(Clone, Copy, PartialEq)]
enum Lines {
    One,
    Two,
    Three,
}

impl MapFoot {
    /// `count`: the photos on the map and, if there are any, those without a
    /// position, in words.
    pub fn new(ctx: &Context, area: Rect, credit: &str, count: Option<(String, Option<String>)>) -> Self {
        let written = |width: f32| ctx.fonts_mut(|fonts| fonts.layout(credit.to_owned(), FontId::proportional(theme::TINY), theme::label_text(), width));
        let around = 2. * CREDIT_PADDING + Vec2::splat(CREDIT_MARGIN);
        let mut credit = written(f32::INFINITY);
        if credit.size().x + around.x > area.width() {
            credit = written((area.width() - around.x - CREDIT_MARGIN).max(0.));
        }
        let credit_rect = Rect::from_min_size(area.max - credit.size() - around, credit.size() + 2. * CREDIT_PADDING);

        let count = count.and_then(|(on_map, unplaced)| Count::new(ctx, area, credit_rect, &on_map, unplaced.as_deref()));
        let usual = credit.rows.len() == 1 && count.as_ref().is_none_or(|count| count.lines == Lines::One && count.beside);
        let top = count.as_ref().map_or(credit_rect.top(), |count| count.rect.top().min(credit_rect.top()));
        let bottom = if usual { area.bottom() } else { top.max(area.center().y) };
        Self { count, credit, credit_rect, clear: Rect::from_min_max(area.min, egui::pos2(area.right(), bottom)) }
    }
    /// Draws both. Returns whether the photos without a position are to be
    /// placed.
    pub fn show(self, ctx: &Context, painter: &egui::Painter) -> bool {
        painter.rect_filled(self.credit_rect, 3., theme::label_scrim_soft());
        painter.galley(self.credit_rect.min + CREDIT_PADDING, self.credit, theme::label_text_strong());
        self.count.is_some_and(|count| count.show(ctx))
    }
}

impl Count {
    /// None on a map that is not even wide enough for the button.
    fn new(ctx: &Context, area: Rect, credit: Rect, on_map: &str, unplaced: Option<&str>) -> Option<Self> {
        let written = |text: &str, width: f32| {
            // The letters stand in the middle of the line, as in a label.
            let format = egui::TextFormat { valign: Align::Center, ..egui::TextFormat::simple(FontId::proportional(theme::SMALL), pal().text_soft) };
            let mut job = egui::text::LayoutJob::single_section(text.to_owned(), format);
            job.wrap.max_width = width;
            ctx.fonts_mut(|fonts| fonts.layout_job(job))
        };
        let around = Self::frame(&ctx.global_style()).total_margin().sum();
        let room = area.width() - 2. * CREDIT_MARGIN - around.x;
        let button = island_text_width(ctx, t("map.place"), 60.);
        if room < button {
            return None;
        }
        let height = |text: &Arc<egui::Galley>| text.size().y;
        let width = |text: &Arc<egui::Galley>| text.size().x;

        let (mut on_map_text, mut unplaced_text) = (written(on_map, f32::INFINITY), unplaced.map(|text| written(text, f32::INFINITY)));
        let with_button = |unplaced: &Arc<egui::Galley>| width(unplaced) + GAP + button;
        // In one line as much is free after the button as before the text.
        let one_line = GAP + width(&on_map_text) + unplaced_text.as_ref().map_or(0., |text| GAP + width(&written("·", f32::INFINITY)) + GAP + with_button(text) + GAP);
        let (lines, size) = if one_line <= room {
            (Lines::One, egui::vec2(one_line, LINE))
        } else {
            on_map_text = written(on_map, room);
            unplaced_text = unplaced.map(|text| written(text, room));
            let first = egui::vec2(width(&on_map_text), GAP + height(&on_map_text));
            match &unplaced_text {
                None => (Lines::Two, first + egui::vec2(0., GAP)),
                Some(text) if with_button(text) <= room => (Lines::Two, egui::vec2(first.x.max(with_button(text)), first.y + LINE)),
                Some(text) => (Lines::Three, egui::vec2(first.x.max(width(text)).max(button), first.y + GAP + height(text) + LINE)),
            }
        };
        let size = size + around;
        let left = area.left() + COUNT_MARGIN.min((area.width() - size.x) / 2.);
        let beside = left + size.x + APART <= credit.left();
        let bottom = if beside { area.bottom() - COUNT_MARGIN } else { credit.top() - APART };
        let rect = Rect::from_min_size(egui::pos2(left, bottom - size.y), size);
        Some(Self { on_map: on_map_text, unplaced: unplaced_text, lines, beside, rect })
    }
    fn frame(style: &egui::Style) -> egui::Frame {
        egui::Frame::popup(style).corner_radius(16).inner_margin(egui::Margin::symmetric(10, 2))
    }
    fn show(self, ctx: &Context) -> bool {
        let mut place = false;
        let mut button = |ui: &mut egui::Ui| {
            place = island_text(ui, "map-place", t("map.place"), 60., false).on_hover_text(t("map.place_hint")).clicked();
        };
        egui::Area::new(Id::unique("map-status")).order(egui::Order::Middle).fixed_pos(self.rect.min).show(ctx, |ui| {
            Self::frame(ui.style()).show(ui, |ui| {
                // A line with the button is as high as one without.
                let line = |ui: &mut egui::Ui, content: &mut dyn FnMut(&mut egui::Ui)| {
                    ui.horizontal(|ui| {
                        ui.allocate_exact_size(egui::vec2(0., LINE), Sense::hover());
                        content(ui);
                    });
                };
                if self.lines == Lines::One {
                    ui.spacing_mut().item_spacing.x = GAP;
                    line(ui, &mut |ui| {
                        ui.label(self.on_map.clone());
                        if let Some(unplaced) = &self.unplaced {
                            ui.label(RichText::new("·").size(theme::SMALL).color(pal().muted));
                            ui.label(unplaced.clone());
                            button(ui);
                        }
                    });
                    return;
                }
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.add_space(GAP);
                ui.label(self.on_map.clone());
                match &self.unplaced {
                    None => ui.add_space(GAP),
                    Some(unplaced) if self.lines == Lines::Two => line(ui, &mut |ui| {
                        ui.label(unplaced.clone());
                        ui.add_space(GAP);
                        button(ui);
                    }),
                    Some(unplaced) => {
                        ui.add_space(GAP);
                        ui.label(unplaced.clone());
                        button(ui);
                    }
                }
            });
        });
        place
    }
}
