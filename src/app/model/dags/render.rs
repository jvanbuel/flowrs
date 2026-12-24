use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use time::OffsetDateTime;

use crate::airflow::model::common::DagRunState;
use crate::ui::constants::AirflowStateColor;
use crate::ui::theme::theme;

use super::DagModel;

/// Width every column but the name and the owners takes together, with the
/// gaps between columns and the side borders.
const FIXED_WIDTH: u16 = 6 + 10 + 10 + 24 + 5 + 2;
/// Width the name gets before the owners get any.
const MIN_NAME_WIDTH: u16 = 24;

impl DagModel {
    pub(super) fn draw_dags(&mut self, area: Rect, buf: &mut Buffer) {
        let theme = theme();
        let owners_width = (area.width.saturating_sub(FIXED_WIDTH + MIN_NAME_WIDTH) / 2).min(20);
        let columns = [
            ("Active", Constraint::Length(6)),
            ("Name", Constraint::Fill(1)),
            ("Owners", Constraint::Length(owners_width)),
            ("Schedule", Constraint::Length(10)),
            ("Next Run", Constraint::Length(10)),
            ("Stats", Constraint::Length(24)),
        ];
        self.table.render_rows(area, buf, columns, |item| {
            [
                if item.is_paused {
                    Line::from(Span::styled("𖣘", Style::default().fg(theme.text_primary)))
                } else {
                    Line::from(Span::styled("𖣘", Style::default().fg(theme.dag_active)))
                },
                Line::from(Span::styled(
                    item.dag_id.to_string(),
                    Style::default().add_modifier(Modifier::BOLD),
                )),
                Line::from(item.owners.join(", ")),
                Line::from(
                    item.timetable_description
                        .clone()
                        .unwrap_or_else(|| "None".to_string()),
                )
                .style(Style::default().fg(theme.schedule_fg)),
                Line::from(item.next_dagrun_create_after.map_or_else(
                    || "None".to_string(),
                    convert_datetimeoffset_to_human_readable_remaining_time,
                )),
                Line::from(self.dag_stats.get(&item.dag_id).map_or_else(
                    || vec![Span::styled("None".to_string(), Style::default())],
                    |stats| {
                        stats
                            .iter()
                            .map(|stat| {
                                Span::styled(
                                    format!("{:>6}", stat.count),
                                    match (&stat.state, stat.count) {
                                        (DagRunState::Running | DagRunState::Failed, 0) => {
                                            Style::default().fg(AirflowStateColor::None.into())
                                        }
                                        _ => Style::default()
                                            .fg(AirflowStateColor::from(&stat.state).into()),
                                    },
                                )
                            })
                            .collect::<Vec<Span>>()
                    },
                )),
            ]
        });
    }
}

fn convert_datetimeoffset_to_human_readable_remaining_time(dt: OffsetDateTime) -> String {
    format_remaining_time(dt, OffsetDateTime::now_utc())
}

fn format_remaining_time(dt: OffsetDateTime, now: OffsetDateTime) -> String {
    let duration = dt.unix_timestamp() - now.unix_timestamp();
    #[expect(
        clippy::cast_sign_loss,
        reason = "value is bounded by terminal/layout dimensions and stays well within the target integer range"
    )]
    let duration = if duration < 0 { 0 } else { duration as u64 };
    let days = duration / (24 * 3600);
    let hours = (duration % (24 * 3600)) / 3600;
    let minutes = (duration % 3600) / 60;
    let seconds = duration % 60;

    match duration {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{minutes}m"),
        3600..=86_399 => format!("{hours}h {minutes:02}m"),
        _ => format!("{days}d {hours:02}h {minutes:02}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::airflow::model::common::Dag;

    #[test]
    fn dag_names_stay_visible_on_a_narrow_terminal() {
        let drawn = |width| {
            let mut dags = DagModel::default();
            dags.table.set_items(vec![Dag {
                dag_id: "example_bash_operator".into(),
                owners: vec!["airflow".to_string()],
                ..Dag::default()
            }]);
            let area = Rect::new(0, 0, width, 5);
            let mut buf = Buffer::empty(area);
            dags.draw_dags(area, &mut buf);
            let text: String = buf
                .content()
                .iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect();
            text
        };

        assert!(drawn(80).contains("example_bash_operator"));
        assert!(!drawn(80).contains("airflow"), "owners make room first");
        assert!(drawn(120).contains("airflow"));
    }

    #[test]
    fn test_format_remaining_time() {
        let now = OffsetDateTime::from_unix_timestamp(0).unwrap();
        let cases = [
            (30, "30s"),
            (60, "1m"),
            (90, "1m"),
            (3600, "1h 00m"),
            (3661, "1h 01m"),
            (86400, "1d 00h 00m"),
        ];
        for (secs, expected) in cases {
            let dt = now + time::Duration::seconds(secs);
            assert_eq!(format_remaining_time(dt, now), expected, "secs={secs}");
        }
    }
}
