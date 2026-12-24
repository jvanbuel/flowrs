use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use time::OffsetDateTime;

use crate::airflow::model::common::gantt::GanttData;
use crate::airflow::model::common::taskinstance::TaskInstanceState;
use crate::airflow::model::common::{TaskId, TaskInstance};

use super::common::state_symbol;
use super::constants::AirflowStateColor;

/// Create a Gantt bar `Line` for a specific task, sized to `width` characters.
/// Each try renders as a colored segment; gaps between tries are empty.
pub fn create_gantt_bar(
    gantt: &GanttData,
    task_id: &TaskId,
    map_index: i64,
    width: usize,
) -> Line<'static> {
    const FILLED_CHAR: &str = "▃";
    const EMPTY_CHAR: &str = " ";

    if width == 0 {
        return Line::default();
    }

    let Some(tries) = gantt.task_tries.get(&(task_id.clone(), map_index)) else {
        return Line::from(EMPTY_CHAR.repeat(width));
    };

    if gantt.window_start.is_none() || gantt.window_end.is_none() {
        return Line::from(EMPTY_CHAR.repeat(width));
    }

    // Build a per-character color map
    // Each character position maps to either None (empty) or Some(Color)
    let mut char_colors: Vec<Option<Color>> = vec![None; width];

    // Paint a `[seg_start, seg_end)` time span into the color map with `color`.
    let paint = |char_colors: &mut [Option<Color>], seg_start: OffsetDateTime, seg_end, color| {
        if seg_end <= seg_start {
            return;
        }
        let start_ratio = gantt.ratio(seg_start);
        let end_ratio = gantt.ratio(seg_end);

        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "value is bounded by terminal/layout dimensions and stays well within the target integer range"
        )]
        let start_col = ((start_ratio * width as f64).floor() as usize).min(width);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "value is bounded by terminal/layout dimensions and stays well within the target integer range"
        )]
        let end_col = ((end_ratio * width as f64)
            .ceil()
            .max(start_col as f64 + 1.0) as usize)
            .min(width);

        for slot in &mut char_colors[start_col..end_col] {
            *slot = Some(color);
        }
    };

    let now = OffsetDateTime::now_utc();
    let queued_color: Color = AirflowStateColor::Queued.into();
    let scheduled_color: Color = AirflowStateColor::Scheduled.into();

    for t in tries {
        // Lead-in phases are painted before the running segment so that, on any
        // overlap, the running (state-colored) bar wins.

        // Scheduled: from `scheduled_when` until the task is queued or starts.
        if let Some(scheduled) = t.scheduled_when {
            let end = t.queued_when.or(t.start_date).unwrap_or(now);
            paint(&mut char_colors, scheduled, end, scheduled_color);
        }

        // Queued: from `queued_when` until the task starts running.
        if let Some(queued) = t.queued_when {
            let end = t.start_date.unwrap_or(now);
            paint(&mut char_colors, queued, end, queued_color);
        }

        // Running: from `start_date` until the task ends (or now, if in progress).
        if let Some(start) = t.start_date {
            let end = t.end_date.unwrap_or(now);
            let color: Color = t
                .state
                .as_ref()
                .map_or(AirflowStateColor::None, AirflowStateColor::from)
                .into();
            paint(&mut char_colors, start, end, color);
        }
    }

    // Convert char_colors into spans by grouping consecutive same-color characters
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut i = 0;
    while i < char_colors.len() {
        let current_color = char_colors[i];
        let mut count = 1;
        while i + count < char_colors.len() && char_colors[i + count] == current_color {
            count += 1;
        }
        match current_color {
            Some(color) => {
                spans.push(Span::styled(
                    FILLED_CHAR.repeat(count),
                    Style::default().fg(color),
                ));
            }
            None => {
                spans.push(Span::raw(EMPTY_CHAR.repeat(count)));
            }
        }
        i += count;
    }

    Line::from(spans)
}

/// The key to the symbols and colors on the task instances panel, in one line.
///
/// It holds only the states in use: those of `tasks`, and what their Gantt
/// bars show, which includes earlier tries and the time spent scheduled and
/// queued.
///
/// Each symbol is joined to its label with a non-breaking space (`\u{a0}`) while
/// items are separated by regular spaces, so a `Paragraph` with `Wrap` reflows
/// the legend onto multiple rows on narrow panels without ever splitting a
/// symbol from its label.
pub fn gantt_legend_line<'a>(
    tasks: impl Iterator<Item = &'a TaskInstance>,
    gantt: &GanttData,
) -> Line<'static> {
    // In the order Airflow phases progress, then terminal states.
    const ORDER: [TaskInstanceState; 12] = [
        TaskInstanceState::Scheduled,
        TaskInstanceState::Queued,
        TaskInstanceState::Running,
        TaskInstanceState::Deferred,
        TaskInstanceState::Restarting,
        TaskInstanceState::Success,
        TaskInstanceState::Failed,
        TaskInstanceState::UpForRetry,
        TaskInstanceState::UpForReschedule,
        TaskInstanceState::Skipped,
        TaskInstanceState::UpstreamFailed,
        TaskInstanceState::Removed,
    ];
    let mut in_use = Vec::new();
    for task in tasks {
        in_use.extend(task.state.as_ref());
        let key = (task.task_id.clone(), task.map_index);
        for task_try in gantt.task_tries.get(&key).into_iter().flatten() {
            in_use.extend(task_try.state.as_ref());
            let scheduled = task_try
                .scheduled_when
                .map(|_| &TaskInstanceState::Scheduled);
            let queued = task_try.queued_when.map(|_| &TaskInstanceState::Queued);
            in_use.extend(scheduled.into_iter().chain(queued));
        }
    }
    ORDER
        .iter()
        .filter(|state| in_use.contains(state))
        .flat_map(|state| {
            [
                state_symbol(AirflowStateColor::from(state)),
                Span::raw(format!("\u{a0}{state}  ")),
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::airflow::model::common::gantt::TaskTryGantt;
    use time::macros::datetime;

    fn make_task(
        task_id: &str,
        try_number: u32,
        start: Option<OffsetDateTime>,
        end: Option<OffsetDateTime>,
        state: Option<TaskInstanceState>,
    ) -> TaskInstance {
        TaskInstance {
            task_id: task_id.into(),
            try_number,
            start_date: start,
            end_date: end,
            state,
            ..Default::default()
        }
    }

    #[test]
    fn the_legend_holds_only_the_states_in_use() {
        let mut retried = make_task(
            "retried",
            2,
            Some(datetime!(2024-01-01 11:00:00 UTC)),
            None,
            Some(TaskInstanceState::Running),
        );
        retried.queued_when = Some(datetime!(2024-01-01 10:59:00 UTC));
        let waiting = make_task("waiting", 0, None, None, None);
        let tasks = [retried, waiting];
        let mut gantt = GanttData::from_task_instances(&tasks);
        gantt
            .task_tries
            .get_mut(&("retried".into(), tasks[0].map_index))
            .unwrap()
            .push(TaskTryGantt {
                try_number: 1,
                state: Some(TaskInstanceState::Failed),
                ..Default::default()
            });

        let legend = |tasks: &[TaskInstance]| gantt_legend_line(tasks.iter(), &gantt).to_string();

        assert_eq!(
            legend(&tasks),
            "○\u{a0}queued  ▶\u{a0}running  ✗\u{a0}failed  "
        );
        assert_eq!(legend(&tasks[1..]), "");
    }

    #[test]
    fn test_bar_creation_missing_task() {
        let tasks = vec![make_task(
            "task_1",
            1,
            Some(datetime!(2024-01-01 10:00:00 UTC)),
            Some(datetime!(2024-01-01 11:00:00 UTC)),
            Some(TaskInstanceState::Success),
        )];
        let gantt = GanttData::from_task_instances(&tasks);
        let bar = create_gantt_bar(&gantt, &"nonexistent".into(), 0, 20);
        let total_chars: usize = bar.spans.iter().map(|s| s.content.chars().count()).sum();
        assert_eq!(total_chars, 20);
    }

    #[test]
    fn test_bar_renders_queued_and_scheduled_segments() {
        // A task scheduled at 10:00, queued at 10:15, started at 10:30, ended at 11:00.
        // The window spans 10:00..11:00, so each phase occupies a quarter of the bar.
        let task = TaskInstance {
            task_id: "task_1".into(),
            try_number: 1,
            scheduled_when: Some(datetime!(2024-01-01 10:00:00 UTC)),
            queued_when: Some(datetime!(2024-01-01 10:15:00 UTC)),
            start_date: Some(datetime!(2024-01-01 10:30:00 UTC)),
            end_date: Some(datetime!(2024-01-01 11:00:00 UTC)),
            state: Some(TaskInstanceState::Success),
            ..Default::default()
        };
        let gantt = GanttData::from_task_instances(&[task]);
        // Window starts at the scheduled time, not the start time.
        assert_eq!(gantt.window_start, Some(datetime!(2024-01-01 10:00:00 UTC)));

        let bar = create_gantt_bar(&gantt, &"task_1".into(), 0, 20);
        let total_chars: usize = bar.spans.iter().map(|s| s.content.chars().count()).sum();
        assert_eq!(total_chars, 20);

        // Expect three distinct colors: scheduled (tan), queued (gray), running (state).
        let scheduled: Color = AirflowStateColor::Scheduled.into();
        let queued: Color = AirflowStateColor::Queued.into();
        let running: Color = AirflowStateColor::Success.into();
        let colors: Vec<Option<Color>> = bar
            .spans
            .iter()
            .flat_map(|s| std::iter::repeat_n(s.style.fg, s.content.chars().count()))
            .collect();
        assert!(
            colors.contains(&Some(scheduled)),
            "scheduled segment missing"
        );
        assert!(colors.contains(&Some(queued)), "queued segment missing");
        assert!(colors.contains(&Some(running)), "running segment missing");
        // Ordering: scheduled comes before queued comes before running.
        let first = |c: Color| colors.iter().position(|&x| x == Some(c)).unwrap();
        assert!(first(scheduled) < first(queued));
        assert!(first(queued) < first(running));
    }

    #[test]
    fn test_airflow_v2_bar_has_no_gap_between_queued_and_running() {
        // Airflow 2 (v2 API) has no `scheduled_when`: a task only carries a
        // queued time followed by the run. The bar must show queued directly
        // adjacent to running, with no blank cells in between.
        let task = TaskInstance {
            task_id: "task_1".into(),
            try_number: 1,
            scheduled_when: None,
            queued_when: Some(datetime!(2024-01-01 10:00:00 UTC)),
            start_date: Some(datetime!(2024-01-01 10:20:00 UTC)),
            end_date: Some(datetime!(2024-01-01 11:00:00 UTC)),
            state: Some(TaskInstanceState::Success),
            ..Default::default()
        };
        let gantt = GanttData::from_task_instances(&[task]);
        // The window starts at the queued time, so the bar fills from the left.
        assert_eq!(gantt.window_start, Some(datetime!(2024-01-01 10:00:00 UTC)));

        let bar = create_gantt_bar(&gantt, &"task_1".into(), 0, 20);
        let colors: Vec<Option<Color>> = bar
            .spans
            .iter()
            .flat_map(|s| std::iter::repeat_n(s.style.fg, s.content.chars().count()))
            .collect();

        // No empty cell appears between the first and last painted cell.
        let first_filled = colors.iter().position(Option::is_some).unwrap();
        let last_filled = colors.iter().rposition(Option::is_some).unwrap();
        assert!(
            colors[first_filled..=last_filled]
                .iter()
                .all(Option::is_some),
            "found a gap between queued and running segments: {colors:?}"
        );
        // And both phases are present (queued then running), no scheduled tan.
        let queued: Color = AirflowStateColor::Queued.into();
        let running: Color = AirflowStateColor::Success.into();
        let scheduled: Color = AirflowStateColor::Scheduled.into();
        assert!(colors.contains(&Some(queued)), "queued segment missing");
        assert!(colors.contains(&Some(running)), "running segment missing");
        assert!(
            !colors.contains(&Some(scheduled)),
            "v2 task should not paint a scheduled segment"
        );
    }

    #[test]
    fn test_bar_renders_queued_segment_for_not_yet_started_task() {
        // A task currently queued (no start_date) should still show a bar.
        let task = TaskInstance {
            task_id: "task_1".into(),
            try_number: 1,
            queued_when: Some(datetime!(2024-01-01 10:00:00 UTC)),
            start_date: None,
            end_date: None,
            state: Some(TaskInstanceState::Queued),
            ..Default::default()
        };
        let gantt = GanttData::from_task_instances(&[task]);
        let bar = create_gantt_bar(&gantt, &"task_1".into(), 0, 20);
        let queued: Color = AirflowStateColor::Queued.into();
        let has_queued = bar.spans.iter().any(|s| s.style.fg == Some(queued));
        assert!(has_queued, "queued task should render a queued segment");
    }
}
