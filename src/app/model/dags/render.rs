use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use time::OffsetDateTime;

use crate::airflow::model::common::dagrun::DagRunState;
use crate::airflow::model::common::{Dag, DagStatistic};
use crate::ui::common::truncate_cols;
use crate::ui::constants::AirflowStateColor;
use crate::ui::theme::theme;

use super::commands::COMMANDS;
use super::DagModel;

/// Width every column but the name and the owners takes together, with the
/// gaps between columns and the side borders.
const FIXED_WIDTH: u16 = 6 + SCHEDULE_WIDTH + 10 + 24 + 5 + 2;
/// Wide enough for `30 2 * * 1-5`.
const SCHEDULE_WIDTH: u16 = 12;
/// Width the name gets before the owners get any.
const MIN_NAME_WIDTH: u16 = 24;

/// The run counts shown per DAG, each six columns wide as in the header.
const COUNTED_STATES: [DagRunState; 4] = [
    DagRunState::Queued,
    DagRunState::Running,
    DagRunState::Success,
    DagRunState::Failed,
];
const COUNTS_HEADER: &str = " Queue   Run    OK  Fail";

impl DagModel {
    pub(super) fn draw_dags(&mut self, area: Rect, buf: &mut Buffer) {
        let theme = theme();
        let muted = Style::default().fg(theme.text_muted);
        let owners_width = (area.width.saturating_sub(FIXED_WIDTH + MIN_NAME_WIDTH) / 2).min(20);
        let columns = [
            ("Active", Constraint::Length(6)),
            ("Name", Constraint::Fill(1)),
            ("Owners", Constraint::Length(owners_width)),
            ("Schedule", Constraint::Length(SCHEDULE_WIDTH)),
            ("Next Run", Constraint::Length(10)),
            (COUNTS_HEADER, Constraint::Length(24)),
        ];
        self.table
            .render_rows(area, buf, &COMMANDS, columns, |item| {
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
                    schedule(item).map_or_else(
                        || Line::styled("manual", muted),
                        |schedule| {
                            Line::styled(
                                truncate_cols(schedule, SCHEDULE_WIDTH.into()),
                                Style::default().fg(theme.schedule_fg),
                            )
                        },
                    ),
                    item.next_dagrun_create_after.map_or_else(
                        || Line::styled("-", muted),
                        |date| {
                            Line::from(convert_datetimeoffset_to_human_readable_remaining_time(
                                date,
                            ))
                        },
                    ),
                    run_counts(self.dag_stats.get(&item.dag_id)),
                ]
            });
    }
}

/// The DAG's schedule in short, or `None` if it only runs when triggered.
fn schedule(dag: &Dag) -> Option<&str> {
    let given = |text: &&str| !text.is_empty();
    let summary = dag.timetable_summary.as_deref().filter(given);
    // Without a summary, Airflow describes a DAG that has no schedule as
    // "Never, external triggers only", and a custom timetable in its own words.
    let schedule = summary.or_else(|| {
        dag.timetable_description
            .as_deref()
            .filter(given)
            .filter(|description| !description.starts_with("Never"))
    })?;
    Some(schedule.strip_suffix(", 0:00:00").unwrap_or(schedule))
}

/// The number of runs per state in [`COUNTED_STATES`], or dashes while they
/// are unknown.
fn run_counts(stats: Option<&Vec<DagStatistic>>) -> Line<'static> {
    let muted = Style::default().fg(theme().text_muted);
    let count_in = |state: &DagRunState| {
        let Some(stats) = stats else {
            return Span::styled(format!("{:>6}", "-"), muted);
        };
        let count = stats
            .iter()
            .find(|stat| stat.state == *state)
            .map_or(0, |stat| stat.count);
        let style = match count {
            0 => muted,
            _ => Style::default().fg(AirflowStateColor::from(state).into()),
        };
        Span::styled(format!("{count:>6}"), style)
    };
    COUNTED_STATES.iter().map(count_in).collect()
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
    fn schedules_are_short() {
        let shown = |summary: Option<&str>, description: &str| {
            let dag = Dag {
                timetable_summary: summary.map(str::to_string),
                timetable_description: Some(description.to_string()),
                ..Dag::default()
            };
            schedule(&dag).map(str::to_string)
        };

        assert_eq!(
            shown(Some("0 0 * * *"), "At 00:00").as_deref(),
            Some("0 0 * * *")
        );
        assert_eq!(shown(Some("1 day, 0:00:00"), "").as_deref(), Some("1 day"));
        assert_eq!(
            shown(None, "After each workday").as_deref(),
            Some("After each workday")
        );
        assert_eq!(shown(None, "Never, external triggers only"), None);
        assert_eq!(shown(None, ""), None);
    }

    #[test]
    fn run_counts_line_up_with_their_header() {
        let stats = vec![
            DagStatistic {
                state: DagRunState::Failed,
                count: 8,
            },
            DagStatistic {
                state: DagRunState::Queued,
                count: 12,
            },
        ];

        assert_eq!(COUNTS_HEADER, " Queue   Run    OK  Fail");
        assert_eq!(
            run_counts(Some(&stats)).to_string(),
            "    12     0     0     8"
        );
        assert_eq!(run_counts(None).to_string(), "     -     -     -     -");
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
