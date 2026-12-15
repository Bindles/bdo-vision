//! Home view painting and scroll handling for the shared planner window.
//!
//! This module owns every Home table, card, detail-rail and wheel path. It only
//! reads the loaded [`HomePage`](crate::planner::HomePage); no code here opens
//! SQLite or reads a settings file.

use super::{
    COLOR_ACCENT, COLOR_FOCUS, COLOR_GOLD, COLOR_LINE, COLOR_MUTED, COLOR_PANEL, COLOR_PANEL_ALT,
    COLOR_SELECTED, COLOR_TEAL, COLOR_TEXT, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT,
    DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, Painter, PlannerApp, PlannerLayout, Rect,
    detail_scroll_offset,
};
use crate::planner::{
    FocusArea, HomePage, HomeTone, PageState, PlannerPage, format_count, format_duration,
};

impl PlannerApp {
    /// The Home rail scrolls its formatted snapshot lines when the goal,
    /// milestones, selected session and reader health do not fit together.
    fn home_detail_max_scroll(&self, layout: &PlannerLayout) -> usize {
        let Some(page) = self.model.home() else {
            return 0;
        };
        if !page.state.is_ready() {
            return 0;
        }
        let lines = page.detail_lines(self.model.selected).len();
        let body_height = (layout.detail.height - 46.0 * self.render_scale).max(0.0);
        home_detail_max_scroll_for(body_height, lines, self.render_scale)
    }

    /// Route one mouse-wheel step over the Home detail rail. Returns false when
    /// the Home view or the rail is not under the pointer.
    pub(super) fn wheel_home_detail(
        &mut self,
        layout: &PlannerLayout,
        x: f32,
        y: f32,
        steps: i16,
    ) -> bool {
        if !matches!(self.model.page(), PlannerPage::Home(_)) || !layout.detail.contains(x, y) {
            return false;
        }
        let max = self.home_detail_max_scroll(layout);
        self.home_detail_scroll = detail_scroll_offset(self.home_detail_scroll, steps, max);
        true
    }

    pub(super) fn paint_home_summary(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let Some(page) = self.model.home() else {
            return;
        };
        let scale = self.render_scale;
        let totals = page.totals;
        let cards = [
            (
                "TODAY UNITS".to_owned(),
                format_count(totals.map(|totals| totals.today_units)),
            ),
            (
                "LIFETIME UNITS".to_owned(),
                format_count(totals.map(|totals| totals.lifetime_units)),
            ),
            ("DAILY GOAL".to_owned(), format_count(page.daily_goal)),
        ];
        for (index, (label, value)) in cards.iter().enumerate() {
            let card = layout.summary[index];
            let missing = if index == 2 {
                page.daily_goal.is_none()
            } else {
                totals.is_none()
            };
            painter.fill(card, COLOR_PANEL);
            painter.fill(
                Rect::new(card.x, card.y, 3.0 * scale, card.height),
                if missing {
                    COLOR_GOLD
                } else if index == 2 {
                    COLOR_TEAL
                } else {
                    COLOR_ACCENT
                },
            );
            painter.text(
                label,
                Rect::new(
                    card.x + 16.0 * scale,
                    card.y + 9.0 * scale,
                    card.width - 28.0 * scale,
                    14.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            painter.text(
                value,
                Rect::new(
                    card.x + 16.0 * scale,
                    card.y + 26.0 * scale,
                    card.width - 28.0 * scale,
                    28.0 * scale,
                ),
                if missing { COLOR_MUTED } else { COLOR_TEXT },
                painter.fonts.heading,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            if index == 2 {
                painter.text(
                    &match page.daily_goal_source.as_str() {
                        "saved" => "Saved in settings.json".to_owned(),
                        "default" => "Default (no saved goal)".to_owned(),
                        _ => "Goal unknown".to_owned(),
                    },
                    Rect::new(
                        card.x + 16.0 * scale,
                        card.y + 58.0 * scale,
                        card.width - 28.0 * scale,
                        13.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        }
    }

    /// Read-only Home session table. Recent sessions are accepted grind and
    /// treasure sessions only; missing insights stay a note, never an empty "no
    /// sessions" claim. The paint code only reads the loaded page.
    pub(super) fn paint_home_table(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let Some(page) = self.model.home() else {
            return;
        };
        let scale = self.render_scale;
        painter.fill(layout.table, COLOR_PANEL);
        painter.fill(layout.table_header, COLOR_PANEL_ALT);
        painter.fill(
            Rect::new(
                layout.table.x,
                layout.table_header.bottom() - 1.0 * scale,
                layout.table.width,
                1.0 * scale,
            ),
            COLOR_LINE,
        );
        let columns = home_table_columns(layout.table.x, layout.table.width);
        for (label, column, flags) in [
            ("SPOT", columns[0], DT_LEFT),
            ("OBSERVED", columns[1], DT_RIGHT),
            ("UNITS", columns[2], DT_RIGHT),
        ] {
            painter.text(
                label,
                Rect::new(
                    column.0 + 10.0 * scale,
                    layout.table_header.y,
                    (column.1 - 20.0 * scale).max(0.0),
                    layout.table_header.height,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        match &page.state {
            PageState::Loading => {
                painter.text(
                    "Reading the local profile…",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y,
                        (layout.table.width - 28.0 * scale).max(0.0),
                        layout.table_rows.height,
                    ),
                    COLOR_MUTED,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                return;
            }
            PageState::Unavailable(message) => {
                painter.text(
                    "Home unavailable",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 16.0 * scale,
                        layout.table.width - 28.0 * scale,
                        24.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    message,
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 44.0 * scale,
                        layout.table.width - 28.0 * scale,
                        (layout.table_rows.height - 56.0 * scale).max(0.0),
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready => {}
        }
        let Some(rows) = page.sessions.as_ref() else {
            painter.text(
                "Recent sessions unavailable",
                Rect::new(
                    layout.table.x + 14.0 * scale,
                    layout.table_rows.y + 16.0 * scale,
                    layout.table.width - 28.0 * scale,
                    24.0 * scale,
                ),
                COLOR_TEXT,
                painter.fonts.body,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
            painter.text(
                page.sessions_note
                    .as_deref()
                    .unwrap_or("Recent sessions are unavailable."),
                Rect::new(
                    layout.table.x + 14.0 * scale,
                    layout.table_rows.y + 44.0 * scale,
                    layout.table.width - 28.0 * scale,
                    (layout.table_rows.height - 56.0 * scale).max(0.0),
                ),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
            return;
        };
        if rows.is_empty() {
            painter.text(
                "No recent grind or treasure sessions.",
                Rect::new(
                    layout.table.x + 14.0 * scale,
                    layout.table_rows.y + 18.0 * scale,
                    layout.table.width - 28.0 * scale,
                    22.0 * scale,
                ),
                COLOR_TEXT,
                painter.fonts.body,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
            painter.text(
                "The insights schema exists, but no qualifying session is recorded.",
                Rect::new(
                    layout.table.x + 14.0 * scale,
                    layout.table_rows.y + 46.0 * scale,
                    layout.table.width - 28.0 * scale,
                    44.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
            return;
        }
        let visible = layout.visible_rows();
        let first = self.model.offset.min(rows.len());
        let count = visible.min(rows.len().saturating_sub(first));
        for slot in 0..count {
            let index = first + slot;
            let row = &rows[index];
            let top = layout.table_rows.y + slot as f32 * layout.row_height;
            let row_rect = Rect::new(
                layout.table_rows.x,
                top,
                layout.table_rows.width,
                layout.row_height,
            );
            if self.model.selected == Some(index) {
                painter.fill(row_rect, COLOR_SELECTED);
                painter.fill(
                    Rect::new(row_rect.x, row_rect.y, 2.0 * scale, row_rect.height),
                    COLOR_ACCENT,
                );
            }
            painter.fill(
                Rect::new(row_rect.x, row_rect.bottom() - 1.0, row_rect.width, 1.0),
                COLOR_LINE,
            );
            let text_top = row_rect.y + (layout.row_height - 18.0 * scale) / 2.0;
            let spot = if row.spot.is_empty() {
                "—"
            } else {
                row.spot.as_str()
            };
            let observed = format_duration(row.observed_seconds);
            let units = format_count(Some(row.units));
            let cells = [
                (spot, columns[0], DT_LEFT, COLOR_TEXT),
                (observed.as_str(), columns[1], DT_RIGHT, COLOR_MUTED),
                (units.as_str(), columns[2], DT_RIGHT, COLOR_TEXT),
            ];
            for (text, column, flags, color) in cells {
                painter.text(
                    text,
                    Rect::new(
                        column.0 + 10.0 * scale,
                        text_top,
                        (column.1 - 20.0 * scale).max(0.0),
                        18.0 * scale,
                    ),
                    color,
                    painter.fonts.small,
                    flags | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        }
        if self.has_focus && self.model.focus == FocusArea::Rows {
            painter.frame(layout.table_rows, COLOR_FOCUS);
        }
        if rows.len() > visible {
            let track = Rect::new(
                layout.table.right() - 6.0 * scale,
                layout.table_rows.y + 4.0 * scale,
                3.0 * scale,
                (layout.table_rows.height - 8.0 * scale).max(1.0),
            );
            painter.fill(track, COLOR_LINE);
            let thumb_height = (track.height * visible as f32 / rows.len() as f32)
                .max(24.0 * scale)
                .min(track.height);
            let max_offset = rows.len().saturating_sub(visible).max(1);
            let thumb_y = track.y
                + (track.height - thumb_height) * self.model.offset as f32 / max_offset as f32;
            painter.fill(
                Rect::new(track.x, thumb_y, track.width, thumb_height),
                COLOR_ACCENT,
            );
        }
    }

    /// Home detail rail: goal, derived milestones, selected session and saved
    /// reader health. The whole rail scrolls as one list when it overflows.
    pub(super) fn paint_home_detail(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let scale = self.render_scale;
        painter.fill(layout.detail, COLOR_PANEL);
        painter.fill(
            Rect::new(
                layout.detail.x,
                layout.detail.y,
                3.0 * scale,
                layout.detail.height,
            ),
            COLOR_LINE,
        );
        painter.text(
            "HOME SNAPSHOT",
            Rect::new(
                layout.detail.x + 16.0 * scale,
                layout.detail.y + 14.0 * scale,
                layout.detail.width - 32.0 * scale,
                16.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        let Some(page) = self.model.home() else {
            return;
        };
        let x = layout.detail.x + 16.0 * scale;
        let width = (layout.detail.width - 32.0 * scale).max(0.0);
        let body_y = layout.detail.y + 46.0 * scale;
        let hint = match &page.state {
            PageState::Loading => Some("Reading the local profile and settings…"),
            PageState::Unavailable(_) => Some("No Home snapshot is available."),
            PageState::Ready => None,
        };
        if let Some(hint) = hint {
            painter.text(
                hint,
                Rect::new(x, body_y, width, (layout.detail.bottom() - body_y).max(0.0)),
                COLOR_MUTED,
                painter.fonts.body,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
            return;
        }
        let lines = page.detail_lines(self.model.selected);
        if lines.is_empty() {
            return;
        }
        let body_height = (layout.detail.bottom() - body_y).max(0.0);
        let line_height = 17.0 * scale;
        let mut visible = (body_height / line_height.max(f32::EPSILON)).floor() as usize;
        let overflows = lines.len() > visible;
        if overflows {
            visible = visible.saturating_sub(1);
        }
        let max_scroll = home_detail_max_scroll_for(body_height, lines.len(), scale);
        let scroll = self.home_detail_scroll.min(max_scroll);
        for (index, line) in lines.iter().skip(scroll).take(visible).enumerate() {
            painter.text(
                &line.text,
                Rect::new(x, body_y + index as f32 * line_height, width, line_height),
                home_tone_color(line.tone),
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        if overflows && visible > 0 {
            painter.text(
                &format!("{} / {} lines · wheel to scroll", scroll + 1, lines.len()),
                Rect::new(
                    x,
                    layout.detail.bottom() - 18.0 * scale,
                    width,
                    14.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }
}

/// Footer text for one loaded Home page.
pub(super) fn footer_text(page: &HomePage) -> String {
    match &page.state {
        PageState::Loading => "Reading the local profile and settings…".to_owned(),
        PageState::Unavailable(_) => "Home snapshot unavailable — F5 retries".to_owned(),
        PageState::Ready => page
            .ledger_note
            .clone()
            .or_else(|| page.settings_note.clone())
            .unwrap_or_else(|| page.basis.clone()),
    }
}

fn home_table_columns(origin_x: f32, width: f32) -> [(f32, f32); 3] {
    super::columns_with(origin_x, width, [0.54, 0.26, 0.20])
}

fn home_tone_color(tone: HomeTone) -> super::COLORREF {
    match tone {
        HomeTone::Normal => COLOR_TEXT,
        HomeTone::Muted => COLOR_MUTED,
        HomeTone::Good => COLOR_TEAL,
        HomeTone::Warning => COLOR_GOLD,
        HomeTone::Heading => COLOR_ACCENT,
    }
}

fn home_detail_max_scroll_for(body_height: f32, lines: usize, scale: f32) -> usize {
    let line_height = (17.0 * scale).max(f32::EPSILON);
    let mut visible = (body_height.max(0.0) / line_height).floor() as usize;
    if lines > visible {
        visible = visible.saturating_sub(1);
    }
    lines.saturating_sub(visible)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_detail_scroll_counts_snapshot_lines_and_reserves_a_hint_line() {
        assert_eq!(home_detail_max_scroll_for(100.0, 20, 1.0), 16);
        assert_eq!(home_detail_max_scroll_for(100.0, 20, 2.0), 19);
        assert_eq!(home_detail_max_scroll_for(1000.0, 20, 1.0), 0);
    }

    #[test]
    fn home_columns_keep_spot_time_and_units_visible() {
        for (width, height) in [(1024.0, 700.0), (1920.0, 1080.0)] {
            let layout = PlannerLayout::for_size(width, height, 1.0);
            let columns = home_table_columns(layout.table.x, layout.table.width);
            assert!(columns[0].1 - 16.0 >= 150.0);
            assert!(columns[1].1 - 16.0 >= 60.0);
            assert!(columns[2].1 - 16.0 >= 44.0);
            assert!((columns[2].0 + columns[2].1 - layout.table.right()).abs() < 0.001);
        }
    }
}
